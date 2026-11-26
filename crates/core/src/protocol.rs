// SPDX-License-Identifier: Apache-2.0
//! WebSocket protocol between the core and every client (desktop window, phone).
//!
//! All messages are JSON objects with a `"type"` field. These Rust types are the
//! single source of truth; `packages/protocol` is generated from them with ts-rs
//! (`cargo test -p boombox-core export_bindings`).
//!
//! Connection flow:
//! 1. Client opens `ws://<host>:<port>/ws`.
//! 2. Client's first message must be [`Command::Auth`] within a few seconds.
//! 3. Core replies [`Event::Welcome`] then [`Event::Snapshot`], then streams events.
//!
//! A client may tag a command with `req_id`; the core answers that command with
//! [`Event::Ack`] or [`Event::Error`] carrying the same `req_id`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::model::{AppId, Device, DeviceId, Levels, MediaAction, MediaInfo, SavedRoute, Stream, StreamId};
use crate::network::FirewallStatus;

/// Bumped on every breaking protocol change.
pub const PROTOCOL_VERSION: u32 = 6;

/// A message from a client to the core.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Request {
    /// Optional client-chosen id echoed back in the matching `ack` / `error`.
    #[serde(default)]
    #[ts(optional)]
    pub req_id: Option<u32>,
    #[serde(flatten)]
    pub command: Command,
}

impl From<Command> for Request {
    fn from(command: Command) -> Self {
        Self { req_id: None, command }
    }
}

/// Commands (client → core).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum Command {
    /// Must be the first message on a connection.
    Auth { token: String },
    /// Send the stream's app to one or more devices (all at once, in sync) and
    /// remember it. Offline devices are saved and join when they connect.
    ///
    /// With `only_stream`, only this stream moves (e.g. one browser tab of
    /// several) and nothing is saved: the app's saved route and its other
    /// streams stay as they are, until the stream ends.
    Route {
        stream_id: StreamId,
        device_ids: Vec<DeviceId>,
        #[serde(default)]
        #[ts(optional)]
        only_stream: Option<bool>,
    },
    /// Forget the app's saved route and send it back to the default device.
    Unroute { stream_id: StreamId },
    /// Forget a saved route without touching live streams.
    ForgetRoute { app_id: AppId },
    /// Set a stream's or a device's volume, 0–100.
    SetVolume { target: VolumeTarget, level: u8 },
    /// Play / pause / next / previous through the OS media session.
    Media { stream_id: StreamId, action: MediaAction },
    /// Where streams go when their device disconnects. `null` = OS default.
    SetFallback { device_id: Option<DeviceId> },
    /// Ask for a pairing QR code for a new phone. Answered with [`Event::Pairing`].
    CreatePairing {},
    /// Open this computer's firewall to phones on the local network, through
    /// the OS's permission prompt. Only accepted from this computer (the
    /// desktop window), never from a phone.
    AllowPhones {},
    /// Allow (`true`) or refuse a device's request to pair ([`Event::PairRequest`]).
    AnswerPairRequest { id: String, allow: bool },
    /// Start (`true`) or stop receiving [`Event::Levels`] on this connection.
    /// Off by default; a client turns it on while its meters are on screen.
    WatchLevels { on: bool },
}

/// What a volume change applies to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum VolumeTarget {
    Stream(StreamId),
    Device(DeviceId),
}

/// Full state, sent right after `welcome`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Snapshot {
    /// Connected devices and remembered offline ones (`connected: false`).
    pub devices: Vec<Device>,
    pub streams: Vec<Stream>,
    pub routes: Vec<SavedRoute>,
    pub fallback_device_id: Option<DeviceId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum NoticeLevel {
    Info,
    Warning,
    Error,
}

/// Events (core → clients). Everything except `welcome`, `pairing`, `ack` and
/// `error` is broadcast to every connected client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum Event {
    /// Authentication succeeded.
    Welcome { server_name: String, protocol_version: u32 },
    Snapshot(Snapshot),
    /// A device appeared (new, or a remembered one reconnected).
    DeviceConnected { device: Device },
    /// A device went away. It stays in the list with `connected: false`.
    DeviceDisconnected { device_id: DeviceId },
    /// A device's name, kind or default flag changed.
    DeviceChanged { device: Device },
    StreamStarted { stream: Stream },
    StreamEnded { stream_id: StreamId },
    /// A stream's app name, title or icon changed.
    StreamChanged { stream: Stream },
    /// A stream now plays on different devices (empty = not linked).
    RouteChanged { stream_id: StreamId, device_ids: Vec<DeviceId>, volume: u8 },
    /// Now-playing info changed (`null` = the app has no media session).
    TrackChanged { stream_id: StreamId, media: Option<MediaInfo> },
    VolumeChanged { target: VolumeTarget, level: u8, muted: bool },
    /// The saved routes table changed; full new table.
    RoutesChanged { routes: Vec<SavedRoute> },
    FallbackChanged { device_id: Option<DeviceId> },
    /// Toast text, e.g. a fallback move or an offline device.
    Notice { level: NoticeLevel, text: String },
    /// Output levels for the VU meters, ~20 per second while something plays,
    /// sent only to clients that sent `watch_levels {on: true}`.
    Levels(Levels),
    /// Answer to `create_pairing`, sent only to the requesting client.
    Pairing {
        url: String,
        /// The same one-time code as 6 digits, to type into the app instead.
        pin: String,
        expires_in_secs: u32,
        qr_svg: String,
        /// `false` when this computer has no local network address, so no
        /// phone can reach the link.
        on_network: bool,
        /// The active firewall and whether it lets phones in; `null` if none.
        firewall: Option<FirewallStatus>,
    },
    /// A device on the network asks to pair (`POST /api/pair-requests`), e.g.
    /// the home-screen app. Any paired screen may answer with
    /// `answer_pair_request` within `expires_in_secs`.
    PairRequest { id: String, name: String, address: String, expires_in_secs: u32 },
    /// That request was answered (here or on another screen), replaced or withdrawn.
    PairRequestClosed { id: String },
    /// A phone (or browser) just paired, e.g. `"Pixel 8 · Chrome"`. Lets the
    /// pairing dialog say so and show a fresh code for the next one.
    ClientPaired { name: String },
    Ack { req_id: u32 },
    Error { req_id: Option<u32>, message: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_wire_format() {
        let json = r#"{"type":"route","req_id":7,"stream_id":"42","device_ids":["bluez_output.x","alsa"]}"#;
        let req: Request = serde_json::from_str(json).unwrap();
        assert_eq!(req.req_id, Some(7));
        assert_eq!(
            req.command,
            Command::Route {
                stream_id: "42".into(),
                device_ids: vec!["bluez_output.x".into(), "alsa".into()],
                only_stream: None,
            }
        );

        let json = r#"{"type":"set_volume","target":{"stream":"42"},"level":70}"#;
        let req: Request = serde_json::from_str(json).unwrap();
        assert_eq!(req.req_id, None);
        assert_eq!(
            req.command,
            Command::SetVolume { target: VolumeTarget::Stream("42".into()), level: 70 }
        );

        let req: Request = serde_json::from_str(r#"{"type":"create_pairing"}"#).unwrap();
        assert_eq!(req.command, Command::CreatePairing {});

        let req: Request = serde_json::from_str(r#"{"type":"watch_levels","on":true}"#).unwrap();
        assert_eq!(req.command, Command::WatchLevels { on: true });
    }

    #[test]
    fn event_wire_format() {
        let ev = Event::RouteChanged {
            stream_id: "42".into(),
            device_ids: vec!["alsa_output.pci".into()],
            volume: 70,
        };
        assert_eq!(
            serde_json::to_string(&ev).unwrap(),
            r#"{"type":"route_changed","stream_id":"42","device_ids":["alsa_output.pci"],"volume":70}"#
        );
        let ev = Event::Levels(Levels { left: 70, right: 64 });
        assert_eq!(serde_json::to_string(&ev).unwrap(), r#"{"type":"levels","left":70,"right":64}"#);
        let ev = Event::Snapshot(Snapshot {
            devices: vec![],
            streams: vec![],
            routes: vec![],
            fallback_device_id: None,
        });
        assert_eq!(
            serde_json::to_string(&ev).unwrap(),
            r#"{"type":"snapshot","devices":[],"streams":[],"routes":[],"fallback_device_id":null}"#
        );
    }
}
