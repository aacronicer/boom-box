// SPDX-License-Identifier: Apache-2.0
//! The `AudioBackend` trait: the only boundary between the core and OS audio code.
//!
//! Each OS gets one crate (`crates/backend-*`) implementing this trait. The core
//! never touches OS APIs directly.

use async_trait::async_trait;
use tokio::sync::{broadcast, watch};

use crate::model::{AppId, Device, DeviceId, Levels, MediaAction, Stream, StreamId};

/// Something changed in the OS audio graph or in a media session.
///
/// Backends report the *observed* state: e.g. after [`AudioBackend::route`] the
/// backend emits `StreamChanged` once the OS actually moved the stream.
#[derive(Debug, Clone, PartialEq)]
pub enum BackendEvent {
    /// A device appeared. `device.connected` is always true.
    DeviceAdded(Device),
    DeviceRemoved(DeviceId),
    /// Any field of a device changed (name, volume, default flag, ...).
    DeviceChanged(Device),
    StreamAdded(Stream),
    StreamRemoved(StreamId),
    /// Any field of a stream changed (device, volume, media info, ...).
    StreamChanged(Stream),
}

/// Where new streams should start, so they are born on the right device
/// instead of being moved there after they began (Windows does this natively
/// with its per-app audio policy). Computed by the engine whenever routes,
/// pins or devices change; a backend that can apply it before a new stream is
/// linked does, and the engine still corrects anything it missed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BirthRoutes {
    /// A new stream of this app whose title is this [`crate::model::title_key`]
    /// resumes a paused tab: these devices.
    pub titles: Vec<(AppId, String, Vec<DeviceId>)>,
    /// The next new stream of this app replaces a pinned stream that just
    /// ended (a playlist's next song): these devices, until the instant.
    pub handovers: Vec<(AppId, Vec<DeviceId>, std::time::Instant)>,
    /// Otherwise the app's saved route (its connected devices, else the fallback).
    pub apps: Vec<(AppId, Vec<DeviceId>)>,
}

impl BirthRoutes {
    /// The devices a new stream of `app` titled `title` (a title key) starts on.
    pub fn lookup(&self, app: &AppId, title: Option<&str>, now: std::time::Instant) -> Option<&[DeviceId]> {
        if let Some(t) = title
            && let Some((_, _, d)) = self.titles.iter().find(|(a, k, _)| a == app && k == t)
        {
            return Some(d);
        }
        if let Some((_, d, _)) = self.handovers.iter().find(|(a, _, until)| a == app && now < *until) {
            return Some(d);
        }
        self.apps.iter().find(|(a, _)| a == app).map(|(_, d)| d.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn birth_lookup_prefers_the_resumed_title_then_the_handover_then_the_app() {
        let now = Instant::now();
        let ff: AppId = "firefox".into();
        let d = |s: &str| vec![DeviceId::from(s)];
        let b = BirthRoutes {
            titles: vec![(ff.clone(), "a long video - youtube".into(), d("jbl"))],
            handovers: vec![(ff.clone(), d("dac"), now + Duration::from_secs(4))],
            apps: vec![(ff.clone(), d("speakers"))],
        };
        assert_eq!(b.lookup(&ff, Some("a long video - youtube"), now), Some(d("jbl").as_slice()));
        assert_eq!(b.lookup(&ff, Some("song two - youtube"), now), Some(d("dac").as_slice()));
        assert_eq!(b.lookup(&ff, None, now + Duration::from_secs(5)), Some(d("speakers").as_slice()), "the hand-over expired");
        assert_eq!(b.lookup(&"spotify".into(), None, now), None);
    }
}

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("unknown stream {0}")]
    UnknownStream(StreamId),
    #[error("unknown or disconnected device {0}")]
    UnknownDevice(DeviceId),
    #[error("not supported: {0}")]
    Unsupported(String),
    #[error("backend is not running")]
    Disconnected,
    #[error("{0}")]
    Other(String),
}

pub type BackendResult<T> = Result<T, BackendError>;

/// Implemented once per OS. All methods must be cheap to call concurrently.
#[async_trait]
pub trait AudioBackend: Send + Sync + 'static {
    /// Short name for logs, e.g. `"pipewire"`.
    fn name(&self) -> &'static str;

    /// Subscribe to changes. Call this *before* [`devices`](Self::devices) /
    /// [`streams`](Self::streams) so nothing is missed in between. If the
    /// receiver lags, the engine re-lists everything and diffs.
    fn subscribe(&self) -> broadcast::Receiver<BackendEvent>;

    /// Every connected output device.
    async fn devices(&self) -> BackendResult<Vec<Device>>;

    /// Every live playback stream, with media info merged in where known.
    async fn streams(&self) -> BackendResult<Vec<Stream>>;

    /// Play one stream on a set of devices (non-empty, sorted). With several
    /// devices the stream plays on all of them at once, kept in sync. Returns
    /// once the request is accepted; the move itself is reported through a
    /// `StreamChanged` event.
    async fn route(&self, stream: &StreamId, devices: &[DeviceId]) -> BackendResult<()>;

    /// Let the OS decide where the stream goes (the default device).
    async fn unroute(&self, stream: &StreamId) -> BackendResult<()>;

    /// Volume 0–100 for one stream.
    async fn set_stream_volume(&self, stream: &StreamId, level: u8) -> BackendResult<()>;

    /// Volume 0–100 for a whole device.
    async fn set_device_volume(&self, device: &DeviceId, level: u8) -> BackendResult<()>;

    /// Media control for the app behind the stream. Returns
    /// [`BackendError::Unsupported`] if the app has no media session.
    async fn media(&self, stream: &StreamId, action: MediaAction) -> BackendResult<()>;

    /// Live output levels of everything playing (the VU meters), updated about
    /// 20 times a second while metering is on, [`Levels::SILENT`] otherwise.
    /// `None` if this backend can't measure levels.
    fn levels(&self) -> Option<watch::Receiver<Levels>> {
        None
    }

    /// Start or stop measuring levels. Metering costs a little CPU (a capture
    /// per busy output), so the engine turns it on only while a client watches.
    fn set_metering(&self, _on: bool) {}

    /// Where new streams should start (see [`BirthRoutes`]). Optional: a
    /// backend that can't place streams before they're linked ignores it.
    fn set_birth_routes(&self, _routes: BirthRoutes) {}

    /// Boom Box is quitting: give back anything borrowed from the OS (e.g.
    /// session manager settings) and stop. Returns once that is done.
    async fn shutdown(&self) {}
}
