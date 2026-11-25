// SPDX-License-Identifier: Apache-2.0
//! One WebSocket client session: authenticate, send welcome + snapshot, then
//! forward engine events and run the client's commands.

use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use boombox_core::engine::LevelWatch;
use boombox_core::network::FirewallError;
use boombox_core::protocol::{Command, Event, PROTOCOL_VERSION, Request};
use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior, interval_at, timeout};
use tracing::{debug, info, warn};

use crate::ApiServer;
use crate::auth::hash_secret;

/// Time a new connection has to send `auth`.
pub(crate) const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
/// Interval between server pings.
const PING_INTERVAL: Duration = Duration::from_secs(30);
/// A client silent for this long (no frames, not even pongs) is dropped.
const IDLE_TIMEOUT: Duration = Duration::from_secs(75);
/// Largest accepted incoming message / frame.
pub(crate) const MAX_MESSAGE_BYTES: usize = 64 * 1024;
/// Longest a single send may take. A client that stops reading (a phone that
/// went to sleep without closing its TCP connection) fills the socket buffer
/// and would otherwise park its session forever, past the idle check.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Close code: the `auth` token was missing, malformed or unknown.
pub const CLOSE_UNAUTHORIZED: u16 = 4401;
/// Close code: no `auth` message arrived within [`AUTH_TIMEOUT`].
pub const CLOSE_AUTH_TIMEOUT: u16 = 4408;
/// Close code: the server could not check the token (e.g. database error).
/// Clients must keep their token and retry.
pub const CLOSE_SERVER_ERROR: u16 = 1011;
/// Close code: the server is shutting down.
const CLOSE_GOING_AWAY: u16 = 1001;

type Sink = SplitSink<WebSocket, Message>;
type Source = SplitStream<WebSocket>;

/// The socket was closed or broke; stop the session.
struct Disconnected;

/// Held by every running session; [`crate::BoundServer::run`] waits until all
/// of them are dropped (bounded) so close frames go out before it returns.
pub(crate) struct SessionGuard(#[allow(dead_code)] pub(crate) mpsc::Sender<()>);

async fn send_message(sink: &mut Sink, msg: Message) -> Result<(), Disconnected> {
    match timeout(SEND_TIMEOUT, sink.send(msg)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) => Err(Disconnected),
        Err(_) => {
            debug!("websocket send timed out; dropping the client");
            Err(Disconnected)
        }
    }
}

async fn send_event(sink: &mut Sink, event: &Event) -> Result<(), Disconnected> {
    let json = match serde_json::to_string(event) {
        Ok(json) => json,
        Err(e) => {
            warn!("failed to serialize event: {e}");
            return Ok(());
        }
    };
    send_message(sink, Message::text(json)).await
}

async fn send_error(
    sink: &mut Sink,
    req_id: Option<u32>,
    message: impl Into<String>,
) -> Result<(), Disconnected> {
    send_event(sink, &Event::Error { req_id, message: message.into() }).await
}

async fn close(sink: &mut Sink, code: u16, reason: &'static str) {
    let frame = CloseFrame { code, reason: Utf8Bytes::from_static(reason) };
    if send_message(sink, Message::Close(Some(frame))).await.is_ok() {
        let _ = timeout(SEND_TIMEOUT, sink.close()).await;
    }
}

/// Parses a text frame. On failure returns the `req_id` if one could be read,
/// so the error can still be matched to the request.
fn parse_request(text: &str) -> Result<Request, (Option<u32>, String)> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| (None, format!("malformed JSON: {e}")))?;
    let req_id = value
        .get("req_id")
        .and_then(serde_json::Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());
    serde_json::from_value(value).map_err(|e| (req_id, format!("invalid request: {e}")))
}

enum AuthOutcome {
    Ok { client: String },
    Rejected,
    /// The token could not be checked; not the client's fault.
    ServerError,
}

/// Waits for the first meaningful frame and checks it is a valid `auth`.
async fn authenticate(api: &ApiServer, sink: &mut Sink, source: &mut Source) -> AuthOutcome {
    loop {
        let Some(Ok(msg)) = source.next().await else { return AuthOutcome::Rejected };
        let text = match msg {
            Message::Text(text) => text,
            Message::Ping(_) | Message::Pong(_) => continue,
            Message::Binary(_) => {
                let _ = send_error(sink, None, "expected an auth message").await;
                return AuthOutcome::Rejected;
            }
            Message::Close(_) => return AuthOutcome::Rejected,
        };
        let (req_id, token) = match parse_request(&text) {
            Ok(Request { req_id, command: Command::Auth { token } }) => (req_id, token),
            Ok(Request { req_id, .. }) => {
                let _ = send_error(sink, req_id, "the first message must be auth").await;
                return AuthOutcome::Rejected;
            }
            Err((req_id, message)) => {
                let _ = send_error(sink, req_id, message).await;
                return AuthOutcome::Rejected;
            }
        };
        // SQLite may wait on its busy timeout; keep it off the async workers.
        let store = api.inner.store.clone();
        let hash = hash_secret(&token);
        let lookup = tokio::task::spawn_blocking(move || store.client_by_token_hash(&hash))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
        return match lookup {
            Ok(Some(client)) => AuthOutcome::Ok { client: client.name },
            Ok(None) => {
                let _ = send_error(sink, req_id, "unknown token; pair this device again").await;
                AuthOutcome::Rejected
            }
            Err(e) => {
                warn!("token lookup failed: {e}");
                let _ = send_error(sink, req_id, "server error while checking the token").await;
                AuthOutcome::ServerError
            }
        };
    }
}

/// Runs a session until the client leaves or the server shuts down.
pub(crate) async fn run_session(
    api: ApiServer,
    socket: WebSocket,
    peer: SocketAddr,
    mut shutdown: watch::Receiver<bool>,
    _guard: SessionGuard,
) {
    let (mut sink, mut source) = socket.split();

    let client = match timeout(AUTH_TIMEOUT, authenticate(&api, &mut sink, &mut source)).await {
        Ok(AuthOutcome::Ok { client }) => client,
        Ok(AuthOutcome::Rejected) => {
            debug!(%peer, "websocket authentication rejected");
            close(&mut sink, CLOSE_UNAUTHORIZED, "unauthorized").await;
            return;
        }
        Ok(AuthOutcome::ServerError) => {
            close(&mut sink, CLOSE_SERVER_ERROR, "server error").await;
            return;
        }
        Err(_) => {
            debug!(%peer, "websocket authentication timed out");
            let _ = send_error(&mut sink, None, "authentication timed out").await;
            close(&mut sink, CLOSE_AUTH_TIMEOUT, "authentication timeout").await;
            return;
        }
    };
    info!(%peer, %client, "client connected");

    // The desktop window connects over loopback; phones never can.
    let local = peer.ip().is_loopback();
    let result = serve(&api, &mut sink, &mut source, &mut shutdown, local).await;
    match result {
        Ok(()) => close(&mut sink, CLOSE_GOING_AWAY, "server shutting down").await,
        Err(Disconnected) => {}
    }
    info!(%peer, %client, "client disconnected");
}

/// The authenticated part of a session. `Ok` means the server is shutting down.
async fn serve(
    api: &ApiServer,
    sink: &mut Sink,
    source: &mut Source,
    shutdown: &mut watch::Receiver<bool>,
    local: bool,
) -> Result<(), Disconnected> {
    let welcome = Event::Welcome {
        server_name: api.inner.config.server_name.clone(),
        protocol_version: PROTOCOL_VERSION,
    };
    send_event(sink, &welcome).await?;
    let (snapshot, mut events) = api.inner.engine.snapshot_and_subscribe();
    send_event(sink, &Event::Snapshot(snapshot)).await?;

    let mut ping = interval_at(Instant::now() + PING_INTERVAL, PING_INTERVAL);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_heard = Instant::now();
    // Output levels for the VU meters, only while the client asks for them.
    let mut levels: Option<LevelWatch> = None;

    loop {
        tokio::select! {
            _ = shutdown.changed() => return Ok(()),
            incoming = source.next() => {
                let msg = match incoming {
                    Some(Ok(msg)) => msg,
                    Some(Err(e)) => {
                        debug!("websocket read error: {e}");
                        return Err(Disconnected);
                    }
                    None => return Err(Disconnected),
                };
                last_heard = Instant::now();
                match msg {
                    Message::Text(text) => handle_text(api, sink, &text, &mut levels, local).await?,
                    Message::Binary(_) => {
                        send_error(sink, None, "binary messages are not supported").await?;
                    }
                    Message::Ping(_) | Message::Pong(_) => {}
                    Message::Close(_) => return Err(Disconnected),
                }
            }
            event = events.recv() => match event {
                Ok(event) => send_event(sink, &event).await?,
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    debug!(missed, "client fell behind; sending a fresh snapshot");
                    let (snapshot, rx) = api.inner.engine.snapshot_and_subscribe();
                    events = rx;
                    send_event(sink, &Event::Snapshot(snapshot)).await?;
                }
                Err(broadcast::error::RecvError::Closed) => return Ok(()),
            },
            level = next_levels(&mut levels) => match level {
                Some(level) => send_event(sink, &Event::Levels(level)).await?,
                // The backend stopped metering for good.
                None => levels = None,
            },
            _ = ping.tick() => {
                if last_heard.elapsed() > IDLE_TIMEOUT {
                    debug!("client stopped answering pings");
                    return Err(Disconnected);
                }
                send_message(sink, Message::Ping(Default::default())).await?;
            }
        }
    }
}

/// The next level change, or never if this client isn't watching levels.
async fn next_levels(levels: &mut Option<LevelWatch>) -> Option<boombox_core::model::Levels> {
    match levels {
        Some(watch) => watch.changed().await,
        None => std::future::pending().await,
    }
}

async fn handle_text(
    api: &ApiServer,
    sink: &mut Sink,
    text: &str,
    levels: &mut Option<LevelWatch>,
    local: bool,
) -> Result<(), Disconnected> {
    let Request { req_id, command } = match parse_request(text) {
        Ok(request) => request,
        Err((req_id, message)) => return send_error(sink, req_id, message).await,
    };
    match command {
        Command::Auth { .. } => send_error(sink, req_id, "already authenticated").await,
        Command::WatchLevels { on } => {
            // Off drops the watch; a backend without metering just never sends levels.
            *levels = if on { levels.take().or_else(|| api.inner.engine.watch_levels()) } else { None };
            match req_id {
                Some(req_id) => send_event(sink, &Event::Ack { req_id }).await,
                None => Ok(()),
            }
        }
        Command::AllowPhones {} => {
            // A phone must never be able to pop an admin prompt on the computer.
            if !local {
                return send_error(sink, req_id, "only the computer itself can change its firewall").await;
            }
            match api.allow_phones().await {
                Ok(_) => match req_id {
                    Some(req_id) => send_event(sink, &Event::Ack { req_id }).await,
                    None => Ok(()),
                },
                Err(FirewallError::Cancelled) => send_error(sink, req_id, "Firewall unchanged: the password prompt was closed.").await,
                Err(FirewallError::Failed(message)) => send_error(sink, req_id, message).await,
            }
        }
        Command::AnswerPairRequest { id, allow } => match api.answer_pair_request(&id, allow).await {
            Ok(()) => match req_id {
                Some(req_id) => send_event(sink, &Event::Ack { req_id }).await,
                None => Ok(()),
            },
            Err(message) => send_error(sink, req_id, message).await,
        },
        Command::CreatePairing {} => match api.create_pairing_for_bound_port() {
            Ok(p) => {
                let (on_network, firewall) = api.network_status().await;
                let event = Event::Pairing {
                    url: p.url,
                    pin: p.pin,
                    expires_in_secs: p.expires_in_secs,
                    qr_svg: p.qr_svg,
                    on_network,
                    firewall,
                };
                send_event(sink, &event).await?;
                match req_id {
                    Some(req_id) => send_event(sink, &Event::Ack { req_id }).await,
                    None => Ok(()),
                }
            }
            Err(e) => {
                warn!("creating a pairing code failed: {e:#}");
                send_error(sink, req_id, format!("could not create a pairing code: {e}")).await
            }
        },
        command => match api.inner.engine.handle(command).await {
            Ok(()) => match req_id {
                Some(req_id) => send_event(sink, &Event::Ack { req_id }).await,
                None => Ok(()),
            },
            Err(e) => send_error(sink, req_id, e.to_string()).await,
        },
    }
}
