// SPDX-License-Identifier: Apache-2.0
//! [`PipeWireBackend`]: the Linux implementation of [`AudioBackend`].
//!
//! A dedicated thread ([`crate::pw_thread`]) mirrors the PipeWire graph and
//! publishes snapshots. An async task merges each snapshot with MPRIS media
//! sessions into the core's model, diffs it against the previous one and
//! broadcasts [`BackendEvent`]s.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use boombox_core::backend::{AudioBackend, BackendError, BackendEvent, BackendResult};
use boombox_core::model::{Device, DeviceId, Levels, MediaAction, MediaInfo, Stream, StreamId};
use tokio::sync::{broadcast, oneshot, watch};
use tracing::{info, warn};

use crate::diff::Model;
use crate::graph::{Graph, GraphStream, linear_from_level};
use crate::mpris::{MediaEvent, MediaSessions};
use crate::pw_thread::{self, Cmd, Target};

const READY_TIMEOUT: Duration = Duration::from_secs(5);

struct Shared {
    graph: Graph,
    model: Model,
}

pub struct PipeWireBackend {
    cmd: pipewire::channel::Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
    events: broadcast::Sender<BackendEvent>,
    media: Option<MediaSessions>,
    levels: watch::Receiver<Levels>,
}

/// The MPRIS player for a stream, keyed by its bus name so the model can tell
/// when several streams (browser tabs) share one.
fn media_lookup(media: Option<&MediaSessions>) -> impl Fn(&GraphStream) -> Option<(String, MediaInfo)> + '_ {
    move |gs| {
        let sessions = media?;
        let hints: Vec<&str> = gs.hints.iter().map(String::as_str).collect();
        sessions.find(gs.pid, &hints).map(|p| (p.bus_name, p.media))
    }
}

impl PipeWireBackend {
    /// Connects to PipeWire (and the session bus for MPRIS, if available) and
    /// waits until the initial graph is known.
    pub async fn start() -> BackendResult<Arc<Self>> {
        let (graph_tx, mut graph_rx) = watch::channel(Graph::default());
        let (ready_tx, ready_rx) = oneshot::channel();
        let (levels_tx, levels) = watch::channel(Levels::SILENT);
        let thread = pw_thread::spawn(graph_tx, levels_tx, ready_tx)
            .map_err(|e| BackendError::Other(format!("cannot start PipeWire thread: {e}")))?;
        match tokio::time::timeout(READY_TIMEOUT, ready_rx).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => return Err(BackendError::Other(format!("PipeWire: {e}"))),
            Ok(Err(_)) => return Err(BackendError::Disconnected),
            Err(_) => {
                let _ = thread.cmd.send(Cmd::Quit);
                return Err(BackendError::Other("PipeWire did not answer within 5 s".into()));
            }
        }

        let media = match MediaSessions::connect().await {
            Ok(m) => Some(m),
            Err(e) => {
                warn!("MPRIS unavailable, no media info or controls: {e}");
                None
            }
        };

        let graph = graph_rx.borrow_and_update().clone();
        let model = Model::build(&graph, media_lookup(media.as_ref()));
        info!(devices = model.devices.len(), streams = model.streams.len(), "PipeWire graph loaded");
        let backend = Arc::new(Self {
            cmd: thread.cmd,
            shared: Arc::new(Mutex::new(Shared { graph, model })),
            events: broadcast::channel(512).0,
            media,
            levels,
        });

        tokio::spawn(merge_loop(
            graph_rx,
            backend.media.clone(),
            backend.shared.clone(),
            backend.events.clone(),
        ));
        Ok(backend)
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, cmd: Cmd) -> BackendResult<()> {
        self.cmd.send(cmd).map_err(|_| BackendError::Disconnected)
    }

    fn stream_node(&self, id: &StreamId) -> BackendResult<(u32, usize)> {
        let sh = self.shared();
        let n = sh.graph.stream_node(id).ok_or_else(|| BackendError::UnknownStream(id.clone()))?;
        Ok((n.id, n.channels()))
    }
}

impl Drop for PipeWireBackend {
    fn drop(&mut self) {
        let _ = self.cmd.send(Cmd::Quit);
    }
}

/// Rebuilds the model whenever the graph or a media session changes.
async fn merge_loop(
    mut graph_rx: watch::Receiver<Graph>,
    media: Option<MediaSessions>,
    shared: Arc<Mutex<Shared>>,
    events: broadcast::Sender<BackendEvent>,
) {
    let mut media_rx = media.as_ref().map(MediaSessions::subscribe);
    loop {
        tokio::select! {
            changed = graph_rx.changed() => {
                if changed.is_err() {
                    warn!("PipeWire connection lost");
                    return; // dropping `events` closes every subscriber
                }
            }
            msg = async {
                match media_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                match msg {
                    Ok(MediaEvent::Changed(_) | MediaEvent::Removed { .. })
                    | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => media_rx = None,
                }
            }
        }
        let graph = graph_rx.borrow_and_update().clone();
        let model = Model::build(&graph, media_lookup(media.as_ref()));
        let mut sh = shared.lock().unwrap_or_else(|e| e.into_inner());
        for ev in Model::diff(&sh.model, &model) {
            let _ = events.send(ev);
        }
        sh.graph = graph;
        sh.model = model;
    }
}

#[async_trait]
impl AudioBackend for PipeWireBackend {
    fn name(&self) -> &'static str {
        "pipewire"
    }

    fn subscribe(&self) -> broadcast::Receiver<BackendEvent> {
        self.events.subscribe()
    }

    async fn devices(&self) -> BackendResult<Vec<Device>> {
        Ok(self.shared().model.devices.values().cloned().collect())
    }

    async fn streams(&self) -> BackendResult<Vec<Stream>> {
        Ok(self.shared().model.streams.values().cloned().collect())
    }

    async fn route(&self, stream: &StreamId, devices: &[DeviceId]) -> BackendResult<()> {
        let (stream_node, target) = {
            let sh = self.shared();
            let node = sh.graph.stream_node(stream).ok_or_else(|| BackendError::UnknownStream(stream.clone()))?;
            let mut members = Vec::with_capacity(devices.len());
            let mut serial = None;
            for device in devices {
                let sink = sh.graph.sink(device).ok_or_else(|| BackendError::UnknownDevice(device.clone()))?;
                serial = Some(sink.serial().ok_or_else(|| BackendError::UnknownDevice(device.clone()))?);
                let name = sh.model.devices.get(device).map_or_else(|| device.to_string(), |d| d.name.clone());
                members.push((device.to_string(), name));
            }
            members.sort();
            members.dedup_by(|a, b| a.0 == b.0);
            let target = match (members.len(), serial) {
                (0, _) => return Err(BackendError::Other("no devices to play on".into())),
                (1, Some(serial)) => Target::Sink { serial },
                _ => Target::Group { members },
            };
            (node.id, target)
        };
        self.send(Cmd::SetTarget { stream_node, target })
    }

    async fn unroute(&self, stream: &StreamId) -> BackendResult<()> {
        let (stream_node, _) = self.stream_node(stream)?;
        self.send(Cmd::SetTarget { stream_node, target: Target::Clear })
    }

    async fn set_stream_volume(&self, stream: &StreamId, level: u8) -> BackendResult<()> {
        let (node, channels) = self.stream_node(stream)?;
        self.send(Cmd::SetVolume { node, channels, linear: linear_from_level(level) })
    }

    async fn set_device_volume(&self, device: &DeviceId, level: u8) -> BackendResult<()> {
        let (node, channels) = {
            let sh = self.shared();
            let n = sh.graph.sink(device).ok_or_else(|| BackendError::UnknownDevice(device.clone()))?;
            (n.id, n.channels())
        };
        self.send(Cmd::SetVolume { node, channels, linear: linear_from_level(level) })
    }

    async fn media(&self, stream: &StreamId, action: MediaAction) -> BackendResult<()> {
        let Some(sessions) = &self.media else {
            return Err(BackendError::Unsupported("media controls need a D-Bus session".into()));
        };
        let (gs, owns_session) = {
            let sh = self.shared();
            let gs = sh.model.meta.get(stream).cloned().ok_or_else(|| BackendError::UnknownStream(stream.clone()))?;
            (gs, sh.model.streams.get(stream).is_some_and(|s| s.media.is_some()))
        };
        // A browser's one media session belongs to one tab; another tab's keys
        // would pause the wrong one.
        if !owns_session {
            return Err(BackendError::Unsupported(format!(
                "{} only lets Boom Box control the tab it reports as playing",
                gs.stream.app_name
            )));
        }
        let hints: Vec<&str> = gs.hints.iter().map(String::as_str).collect();
        let player = sessions
            .find(gs.pid, &hints)
            .ok_or_else(|| BackendError::Unsupported(format!("{} has no media controls", gs.stream.app_name)))?;
        sessions
            .control(&player.bus_name, action)
            .await
            .map_err(|e| BackendError::Other(format!("media control failed: {e}")))
    }

    fn levels(&self) -> Option<watch::Receiver<Levels>> {
        Some(self.levels.clone())
    }

    async fn shutdown(&self) {
        let (tx, rx) = oneshot::channel();
        if self.send(Cmd::Shutdown(tx)).is_ok()
            && tokio::time::timeout(Duration::from_secs(1), rx).await.is_err()
        {
            warn!("PipeWire did not confirm the shutdown within 1 s");
        }
    }

    fn set_birth_routes(&self, routes: boombox_core::backend::BirthRoutes) {
        if self.send(Cmd::BirthRoutes(routes)).is_err() {
            warn!("cannot update where new streams start: PipeWire thread is gone");
        }
    }

    fn set_metering(&self, on: bool) {
        if self.send(Cmd::Metering(on)).is_err() {
            warn!("cannot switch level metering: PipeWire thread is gone");
        }
    }

}
