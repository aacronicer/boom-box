// SPDX-License-Identifier: Apache-2.0
//! Pairing by approval: a phone on the network asks to connect, a screen that
//! is already paired (normally the desktop window) says yes or no.
//!
//! This is how the home-screen app pairs without a camera: it already knows
//! which computer it belongs to (it was added from that address), it only
//! needs permission. Requests are cheap to make, so they are capped: one
//! waiting request per address, a few in total, two minutes each.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::auth::random_secret;

/// How long a request waits for an answer.
pub(crate) const REQUEST_TTL: Duration = Duration::from_secs(120);
/// How long an answer waits for the phone to collect it.
const ANSWER_TTL: Duration = Duration::from_secs(60);
/// Waiting requests at most, across all addresses.
const MAX_WAITING: usize = 8;
const ID_BYTES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Waiting,
    /// The token to hand over when the phone asks next.
    Approved(String),
    Denied,
}

struct Request {
    id: String,
    name: String,
    peer: IpAddr,
    state: State,
    /// Waiting: when it expires. Answered: when the answer is dropped.
    until: Instant,
}

/// What the phone learns when it asks about its request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Waiting,
    Approved(String),
    Denied,
    /// Expired, already collected, or never existed.
    Gone,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum AnswerError {
    #[error("This request has expired or was already answered.")]
    Gone,
}

#[derive(Default)]
pub(crate) struct PairRequests {
    list: Vec<Request>,
}

impl PairRequests {
    fn prune(&mut self, now: Instant) {
        self.list.retain(|r| r.until > now);
    }

    /// A new request from `peer`. Replaces that address's waiting request, if
    /// any (returned, so screens can drop its prompt). `None` when too many
    /// are waiting.
    pub(crate) fn create(&mut self, name: String, peer: IpAddr) -> Result<Option<(String, Option<String>)>> {
        let now = Instant::now();
        self.prune(now);
        let replaced = self
            .list
            .iter()
            .position(|r| r.peer == peer && r.state == State::Waiting)
            .map(|i| self.list.remove(i).id);
        if self.list.iter().filter(|r| r.state == State::Waiting).count() >= MAX_WAITING {
            return Ok(None);
        }
        let id = random_secret(ID_BYTES)?;
        self.list.push(Request { id: id.clone(), name, peer, state: State::Waiting, until: now + REQUEST_TTL });
        Ok(Some((id, replaced)))
    }

    /// The waiting request `id`'s device name, before answering it.
    pub(crate) fn waiting_name(&mut self, id: &str) -> Result<String, AnswerError> {
        self.prune(Instant::now());
        self.list
            .iter()
            .find(|r| r.id == id && r.state == State::Waiting)
            .map(|r| r.name.clone())
            .ok_or(AnswerError::Gone)
    }

    /// Answers a waiting request: `Some(token)` approves, `None` denies.
    pub(crate) fn answer(&mut self, id: &str, token: Option<String>) -> Result<(), AnswerError> {
        let now = Instant::now();
        self.prune(now);
        let r = self.list.iter_mut().find(|r| r.id == id && r.state == State::Waiting).ok_or(AnswerError::Gone)?;
        r.state = token.map_or(State::Denied, State::Approved);
        r.until = now + ANSWER_TTL;
        Ok(())
    }

    /// The phone asks about its request; an answer is handed over once.
    pub(crate) fn poll(&mut self, id: &str) -> Outcome {
        self.prune(Instant::now());
        let Some(i) = self.list.iter().position(|r| r.id == id) else { return Outcome::Gone };
        match &self.list[i].state {
            State::Waiting => Outcome::Waiting,
            State::Approved(_) | State::Denied => match self.list.remove(i).state {
                State::Approved(token) => Outcome::Approved(token),
                _ => Outcome::Denied,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn approve_then_collect_once() {
        let mut reqs = PairRequests::default();
        let (id, replaced) = reqs.create("iPhone".into(), ip("192.168.1.20")).unwrap().unwrap();
        assert_eq!(replaced, None);
        assert_eq!(reqs.poll(&id), Outcome::Waiting);
        assert_eq!(reqs.waiting_name(&id).unwrap(), "iPhone");
        reqs.answer(&id, Some("tok".into())).unwrap();
        assert_eq!(reqs.answer(&id, None), Err(AnswerError::Gone), "answered once");
        assert_eq!(reqs.poll(&id), Outcome::Approved("tok".into()));
        assert_eq!(reqs.poll(&id), Outcome::Gone, "the token is handed over once");
    }

    #[test]
    fn deny() {
        let mut reqs = PairRequests::default();
        let (id, _) = reqs.create("Stranger".into(), ip("192.168.1.66")).unwrap().unwrap();
        reqs.answer(&id, None).unwrap();
        assert_eq!(reqs.poll(&id), Outcome::Denied);
    }

    #[test]
    fn one_waiting_request_per_address_and_a_cap() {
        let mut reqs = PairRequests::default();
        let (first, _) = reqs.create("A".into(), ip("192.168.1.20")).unwrap().unwrap();
        let (second, replaced) = reqs.create("A again".into(), ip("192.168.1.20")).unwrap().unwrap();
        assert_eq!(replaced.as_deref(), Some(first.as_str()));
        assert_eq!(reqs.poll(&first), Outcome::Gone);
        assert_eq!(reqs.poll(&second), Outcome::Waiting);
        for n in 0..MAX_WAITING - 1 {
            assert!(reqs.create("x".into(), ip(&format!("10.0.0.{n}"))).unwrap().is_some());
        }
        assert!(reqs.create("too many".into(), ip("10.0.1.1")).unwrap().is_none());
    }
}
