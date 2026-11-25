// SPDX-License-Identifier: Apache-2.0
//! Letting phones reach this computer: the OS firewall.
//!
//! Phones connect to the core over the local network, so a firewall that
//! blocks the core's port silently breaks pairing. Each OS implements
//! [`Firewall`] in its `crates/backend-*`; the API layer reports the status
//! with every pairing code and, when the desktop window asks, lets the user
//! open the port for the local network through the OS's own permission prompt.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FirewallKind {
    /// Ubuntu, Debian, Mint, Pop!_OS…
    Ufw,
    /// Fedora, openSUSE, RHEL…
    Firewalld,
    /// Windows Defender Firewall.
    Windows,
}

/// An active firewall on this computer and what it does to phones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FirewallStatus {
    pub kind: FirewallKind,
    /// `true`: phones on the local network get through; `false`: they are
    /// blocked; `null`: can't tell without admin rights (e.g. ufw's rules).
    pub phones_allowed: Option<bool>,
}

#[derive(Debug, thiserror::Error)]
pub enum FirewallError {
    /// The user closed the password prompt.
    #[error("cancelled")]
    Cancelled,
    /// Shown to the user as is.
    #[error("{0}")]
    Failed(String),
}

/// One OS's firewall. Methods may run commands and block: call them off the
/// async workers.
pub trait Firewall: Send + Sync + 'static {
    /// The firewall standing between phones and TCP `port` on `lan_ip`, or
    /// `None` when no active firewall is found.
    fn status(&self, port: u16, lan_ip: IpAddr) -> Option<FirewallStatus>;

    /// Allows TCP `port` from `lan_ip`'s local network (only), asking the user
    /// for permission the OS's way. Returns the network it opened, e.g.
    /// `192.168.1.0/24`.
    fn allow_phones(&self, port: u16, lan_ip: IpAddr) -> Result<String, FirewallError>;
}
