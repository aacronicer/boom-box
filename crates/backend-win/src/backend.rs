// SPDX-License-Identifier: Apache-2.0
//! [`WindowsBackend`]: the Windows implementation of [`AudioBackend`].
//!
//! Three threads own the OS objects: `wasapi` (devices, sessions, routing),
//! `media` (SMTC) and `meter` (VU levels). An async task merges the audio and
//! media snapshots into the core's model, diffs it against the previous one
//! and broadcasts [`BackendEvent`]s.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use boombox_core::backend::{AudioBackend, BackendError, BackendEvent, BackendResult};
use boombox_core::model::{Device, DeviceId, Levels, MediaAction, Stream, StreamId};
use tokio::sync::{broadcast, oneshot, watch};
use tracing::{info, warn};

use crate::model::{AudioSnapshot, MediaSession, Model, StreamMeta};
use crate::wasapi::{Cmd, CmdError};
use crate::{media, meter, multi, wasapi};

const READY_TIMEOUT: Duration = Duration::from_secs(5);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

pub struct WindowsBackend {
    audio: wasapi::Sender,
    media: Option<media::Sender>,
    meter: Option<meter::Sender>,
    model: Arc<Mutex<Model>>,
    events: broadcast::Sender<BackendEvent>,
    levels: watch::Receiver<Levels>,
}

fn lock(m: &Mutex<Model>) -> MutexGuard<'_, Model> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl From<CmdError> for BackendError {
    fn from(e: CmdError) -> Self {
        match e {
            CmdError::UnknownDevice => BackendError::Other("the device is not available".into()),
            CmdError::UnknownStream => BackendError::Other("the app stopped playing".into()),
            CmdError::NoPolicy => BackendError::Unsupported(e.to_string()),
            CmdError::Os(e) => BackendError::Other(format!("Windows: {}", e.message())),
            CmdError::Thread(e) => BackendError::Other(e),
        }
    }
}

impl WindowsBackend {
    /// Opens the Windows audio APIs and waits for the first scan.
    pub async fn start() -> BackendResult<Arc<Self>> {
        let (audio_tx, mut audio_rx) = watch::channel(AudioSnapshot::default());
        let (ready_tx, ready_rx) = oneshot::channel();
        let audio = wasapi::spawn(audio_tx, ready_tx)
            .map_err(|e| BackendError::Other(format!("cannot start the audio thread: {e}")))?;
        match tokio::time::timeout(READY_TIMEOUT, ready_rx).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => return Err(BackendError::Other(e)),
            Ok(Err(_)) => return Err(BackendError::Disconnected),
            Err(_) => {
                let _ = audio.send(wasapi::Msg::Quit);
                return Err(BackendError::Other("Windows audio did not answer within 5 s".into()));
            }
        }

        let (media_tx, media_rx) = watch::channel(Vec::<MediaSession>::new());
        let media = media::spawn(media_tx)
            .map_err(|e| warn!("no media info or controls: {e}"))
            .ok();
        let (levels_tx, levels) = watch::channel(Levels::SILENT);
        let meter = meter::spawn(levels_tx).map_err(|e| warn!("no VU meters: {e}")).ok();

        let model = Model::build(&audio_rx.borrow_and_update(), &media_rx.borrow());
        info!(devices = model.devices.len(), streams = model.streams.len(), "Windows audio loaded");
        let backend = Arc::new(Self {
            audio,
            media,
            meter,
            model: Arc::new(Mutex::new(model)),
            events: broadcast::channel(512).0,
            levels,
        });
        tokio::spawn(merge_loop(audio_rx, media_rx, backend.model.clone(), backend.events.clone()));
        Ok(backend)
    }

    fn meta(&self, id: &StreamId) -> BackendResult<StreamMeta> {
        lock(&self.model).meta.get(id).cloned().ok_or_else(|| BackendError::UnknownStream(id.clone()))
    }

    fn has_device(&self, id: &DeviceId) -> bool {
        lock(&self.model).devices.contains_key(id)
    }

    async fn command(&self, cmd: Cmd) -> BackendResult<()> {
        let (tx, rx) = oneshot::channel();
        self.audio.send(wasapi::Msg::Cmd(cmd, tx)).map_err(|_| BackendError::Disconnected)?;
        match tokio::time::timeout(COMMAND_TIMEOUT, rx).await {
            Ok(Ok(result)) => result.map_err(Into::into),
            Ok(Err(_)) => Err(BackendError::Disconnected),
            Err(_) => Err(BackendError::Other("Windows audio did not answer".into())),
        }
    }
}

impl Drop for WindowsBackend {
    fn drop(&mut self) {
        let _ = self.audio.send(wasapi::Msg::Quit);
        if let Some(m) = &self.media {
            let _ = m.send(media::Msg::Quit);
        }
        if let Some(m) = &self.meter {
            let _ = m.send(meter::Msg::Quit);
        }
    }
}

/// Splits a device set (endpoint, latency ms) into where the app itself
/// plays, the slowest device, and the copies with how long each is held back
/// to match it (see `multi`). On a tie the first device stays primary.
fn plan_group(mut devices: Vec<(String, u32)>) -> (String, Vec<(String, u32)>) {
    let mut best = 0;
    for (i, (_, latency)) in devices.iter().enumerate() {
        if *latency > devices[best].1 {
            best = i;
        }
    }
    let (primary, primary_latency) = devices.remove(best);
    let copies = devices.into_iter().map(|(id, l)| (id, primary_latency.saturating_sub(l))).collect();
    (primary, copies)
}

/// Rebuilds the model whenever the audio graph or a media session changes.
async fn merge_loop(
    mut audio: watch::Receiver<AudioSnapshot>,
    mut media: watch::Receiver<Vec<MediaSession>>,
    model: Arc<Mutex<Model>>,
    events: broadcast::Sender<BackendEvent>,
) {
    let mut media_open = true;
    loop {
        tokio::select! {
            r = audio.changed() => if r.is_err() { return },
            r = media.changed(), if media_open => if r.is_err() { media_open = false; continue },
        }
        let new = Model::build(&audio.borrow_and_update(), &media.borrow_and_update());
        let diff = {
            let mut m = lock(&model);
            let diff = Model::diff(&m, &new);
            *m = new;
            diff
        };
        for ev in diff {
            let _ = events.send(ev);
        }
    }
}

#[async_trait]
impl AudioBackend for WindowsBackend {
    fn name(&self) -> &'static str {
        "wasapi"
    }

    fn subscribe(&self) -> broadcast::Receiver<BackendEvent> {
        self.events.subscribe()
    }

    async fn devices(&self) -> BackendResult<Vec<Device>> {
        Ok(lock(&self.model).devices.values().cloned().collect())
    }

    async fn streams(&self) -> BackendResult<Vec<Stream>> {
        Ok(lock(&self.model).streams.values().cloned().collect())
    }

    async fn route(&self, stream: &StreamId, devices: &[DeviceId]) -> BackendResult<()> {
        let pid = self.meta(stream)?.pid;
        if devices.is_empty() {
            return self.unroute(stream).await;
        }
        let (primary, copies) = {
            let m = lock(&self.model);
            let mut known = Vec::new();
            for id in devices {
                let d = m.devices.get(id).ok_or_else(|| BackendError::UnknownDevice(id.clone()))?;
                let latency = d.latency_ms.unwrap_or_else(|| multi::estimated_latency_ms(d.kind));
                known.push((id.as_str().to_owned(), latency));
            }
            plan_group(known)
        };
        self.command(Cmd::Route { pid, device: Some(primary), copies }).await
    }

    async fn unroute(&self, stream: &StreamId) -> BackendResult<()> {
        let pid = self.meta(stream)?.pid;
        self.command(Cmd::Route { pid, device: None, copies: Vec::new() }).await
    }

    async fn set_stream_volume(&self, stream: &StreamId, level: u8) -> BackendResult<()> {
        let pid = self.meta(stream)?.pid;
        self.command(Cmd::SetSessionVolume { pid, level }).await
    }

    async fn set_device_volume(&self, device: &DeviceId, level: u8) -> BackendResult<()> {
        if !self.has_device(device) {
            return Err(BackendError::UnknownDevice(device.clone()));
        }
        self.command(Cmd::SetDeviceVolume { id: device.as_str().to_owned(), level }).await
    }

    async fn media(&self, stream: &StreamId, action: MediaAction) -> BackendResult<()> {
        let source = self
            .meta(stream)?
            .media_source
            .ok_or_else(|| BackendError::Unsupported("this app has no media controls".into()))?;
        let sender = self.media.as_ref().ok_or_else(|| BackendError::Unsupported("no media controls".into()))?;
        let (tx, rx) = oneshot::channel();
        sender.send(media::Msg::Action { source, action, reply: tx }).map_err(|_| BackendError::Disconnected)?;
        match tokio::time::timeout(COMMAND_TIMEOUT, rx).await {
            Ok(Ok(r)) => r.map_err(BackendError::Other),
            Ok(Err(_)) => Err(BackendError::Disconnected),
            Err(_) => Err(BackendError::Other("the app did not answer".into())),
        }
    }

    fn levels(&self) -> Option<watch::Receiver<Levels>> {
        self.meter.as_ref().map(|_| self.levels.clone())
    }

    fn set_metering(&self, on: bool) {
        if let Some(m) = &self.meter {
            let _ = m.send(meter::Msg::Metering(on));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::plan_group;

    #[test]
    fn the_slowest_device_plays_the_original() {
        let (primary, copies) = plan_group(vec![("wired".into(), 10), ("bt".into(), 180), ("hdmi".into(), 30)]);
        assert_eq!(primary, "bt");
        assert_eq!(copies, vec![("wired".to_owned(), 170), ("hdmi".to_owned(), 150)]);
        let (primary, copies) = plan_group(vec![("a".into(), 10), ("b".into(), 10)]);
        assert_eq!(primary, "a");
        assert_eq!(copies, vec![("b".to_owned(), 0)]);
        let (primary, copies) = plan_group(vec![("only".into(), 10)]);
        assert_eq!(primary, "only");
        assert!(copies.is_empty());
    }
}
