// SPDX-License-Identifier: Apache-2.0
//! The `AudioBackend` trait: the only boundary between the core and OS audio code.
//!
//! Each OS gets one crate (`crates/backend-*`) implementing this trait. The core
//! never touches OS APIs directly.

use async_trait::async_trait;
use tokio::sync::{broadcast, watch};

use crate::model::{Device, DeviceId, Levels, MediaAction, Stream, StreamId};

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
}
