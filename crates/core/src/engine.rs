// SPDX-License-Identifier: Apache-2.0
//! The routing engine: owns all routing state, enforces saved routes through the
//! backend, handles fallback/restore and broadcasts protocol events.
//!
//! Locking rule: `state` is a std mutex that is never held across an `.await`.
//! Event handlers decide what to do under the lock, then run backend calls after
//! releasing it. Events are broadcast while the lock is held, so a snapshot taken
//! together with a subscription never misses or repeats an event.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::broadcast;
use tracing::{debug, info, warn};

use crate::backend::{AudioBackend, BackendError, BackendEvent};
use crate::model::{
    AppId, Device, DeviceId, MediaAction, SavedRoute, Stream, StreamId, clamp_level,
};
use crate::protocol::{Command, Event, NoticeLevel, Snapshot, VolumeTarget};
use crate::store::{KnownDevice, Store};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("unknown stream {0}")]
    UnknownStream(StreamId),
    #[error("unknown device {0}")]
    UnknownDevice(DeviceId),
    #[error("device {0} is not connected")]
    DeviceOffline(DeviceId),
    #[error("{0} is handled by the API layer, not the engine")]
    NotEngineCommand(&'static str),
    #[error(transparent)]
    Backend(#[from] BackendError),
    #[error("database error: {0}")]
    Store(#[from] rusqlite::Error),
}

pub type EngineResult<T> = Result<T, EngineError>;

/// How many events a slow client may fall behind before it must resync.
const EVENT_BUFFER: usize = 1024;

#[derive(Default)]
struct State {
    /// Connected devices plus remembered offline ones.
    devices: BTreeMap<DeviceId, Device>,
    streams: BTreeMap<StreamId, Stream>,
    routes: BTreeMap<AppId, SavedRoute>,
    fallback: Option<DeviceId>,
    /// The last device each stream was linked to. Survives the unlink that
    /// happens just before a device disappears, so fallback knows what moved.
    last_device: HashMap<StreamId, DeviceId>,
}

impl State {
    fn connected(&self, id: &DeviceId) -> bool {
        self.devices.get(id).is_some_and(|d| d.connected)
    }

    fn device_name(&self, id: &DeviceId) -> String {
        self.devices.get(id).map_or_else(|| id.to_string(), |d| d.name.clone())
    }

    fn routes_vec(&self) -> Vec<SavedRoute> {
        self.routes.values().cloned().collect()
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            devices: self.devices.values().cloned().collect(),
            streams: self.streams.values().cloned().collect(),
            routes: self.routes_vec(),
            fallback_device_id: self.fallback.clone(),
        }
    }

    /// Where a stream should be, given its app's saved route.
    /// `None` = no opinion (leave it where the OS put it).
    fn desired_device(&self, stream: &Stream) -> Option<DeviceId> {
        let route = self.routes.get(&stream.app_id)?;
        if self.connected(&route.device_id) {
            Some(route.device_id.clone())
        } else {
            self.fallback.clone().filter(|f| self.connected(f))
        }
    }
}

/// "A, B" with duplicates removed, keeping first-seen order.
fn join_unique(mut names: Vec<String>) -> String {
    let mut seen = std::collections::HashSet::new();
    names.retain(|n| seen.insert(n.clone()));
    names.join(", ")
}

/// Work decided under the state lock and run after it is released.
#[derive(Debug)]
enum Action {
    Route(StreamId, DeviceId),
    StreamVolume(StreamId, u8),
}

struct Inner {
    backend: Arc<dyn AudioBackend>,
    store: Arc<Store>,
    state: Mutex<State>,
    events: broadcast::Sender<Event>,
}

/// Cheap-to-clone handle to the running engine.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

impl Engine {
    /// Loads saved state, takes the backend's current view, enforces saved
    /// routes and starts following backend events.
    pub async fn start(backend: Arc<dyn AudioBackend>, store: Arc<Store>) -> EngineResult<Self> {
        let rx = backend.subscribe();
        let (events, _) = broadcast::channel(EVENT_BUFFER);
        let engine = Engine {
            inner: Arc::new(Inner {
                backend,
                store,
                state: Mutex::new(State::default()),
                events,
            }),
        };

        {
            let store = &engine.inner.store;
            let mut st = engine.state();
            for known in store.known_devices()? {
                st.devices.insert(
                    known.id.clone(),
                    Device {
                        id: known.id,
                        name: known.name,
                        kind: known.kind,
                        connected: false,
                        is_default: false,
                        volume: 0,
                        muted: false,
                    },
                );
            }
            for route in store.routes()? {
                st.routes.insert(route.app_id.clone(), route);
            }
            st.fallback = store.fallback_device()?;
        }

        engine.resync().await?;
        info!(backend = engine.inner.backend.name(), "routing engine started");

        let task = engine.clone();
        tokio::spawn(async move { task.run(rx).await });
        Ok(engine)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn emit(&self, event: Event) {
        // No receivers is fine: nobody is connected.
        let _ = self.inner.events.send(event);
    }

    pub fn backend_name(&self) -> &'static str {
        self.inner.backend.name()
    }

    /// Current full state plus a receiver for everything after it.
    pub fn snapshot_and_subscribe(&self) -> (Snapshot, broadcast::Receiver<Event>) {
        let st = self.state();
        let rx = self.inner.events.subscribe();
        (st.snapshot(), rx)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.state().snapshot()
    }

    /// Broadcast a toast to every client.
    pub fn notice(&self, level: NoticeLevel, text: impl Into<String>) {
        self.emit(Event::Notice { level, text: text.into() });
    }

    // ------------------------------------------------------------------
    // Backend events
    // ------------------------------------------------------------------

    async fn run(self, mut rx: broadcast::Receiver<BackendEvent>) {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    let actions = self.on_backend_event(ev);
                    self.run_actions(actions).await;
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    warn!(missed = n, "engine lagged behind backend events; resyncing");
                    if let Err(e) = self.resync().await {
                        warn!("resync failed: {e}");
                    }
                }
                Err(broadcast::error::RecvError::Closed) => {
                    warn!("backend event channel closed; engine stopped following changes");
                    self.notice(NoticeLevel::Error, "Lost connection to the audio system.");
                    return;
                }
            }
        }
    }

    /// Re-lists devices and streams from the backend and reconciles by feeding
    /// synthetic events through the normal handlers.
    async fn resync(&self) -> EngineResult<()> {
        let devices = self.inner.backend.devices().await?;
        let streams = self.inner.backend.streams().await?;
        let mut synthetic = Vec::new();
        {
            let st = self.state();
            for d in &devices {
                match st.devices.get(&d.id) {
                    Some(old) if old.connected => {
                        if old != d {
                            synthetic.push(BackendEvent::DeviceChanged(d.clone()));
                        }
                    }
                    _ => synthetic.push(BackendEvent::DeviceAdded(d.clone())),
                }
            }
            for old in st.devices.values().filter(|d| d.connected) {
                if !devices.iter().any(|d| d.id == old.id) {
                    synthetic.push(BackendEvent::DeviceRemoved(old.id.clone()));
                }
            }
            for old in st.streams.values() {
                if !streams.iter().any(|s| s.id == old.id) {
                    synthetic.push(BackendEvent::StreamRemoved(old.id.clone()));
                }
            }
            for s in &streams {
                match st.streams.get(&s.id) {
                    Some(old) if old == s => {}
                    Some(_) => synthetic.push(BackendEvent::StreamChanged(s.clone())),
                    None => synthetic.push(BackendEvent::StreamAdded(s.clone())),
                }
            }
        }
        for ev in synthetic {
            let actions = self.on_backend_event(ev);
            self.run_actions(actions).await;
        }
        Ok(())
    }

    fn on_backend_event(&self, ev: BackendEvent) -> Vec<Action> {
        debug!(?ev, "backend event");
        let mut st = self.state();
        match ev {
            BackendEvent::DeviceAdded(device) => self.on_device_added(&mut st, device),
            BackendEvent::DeviceRemoved(id) => self.on_device_removed(&mut st, id),
            BackendEvent::DeviceChanged(device) => {
                if !st.devices.get(&device.id).is_some_and(|d| d.connected) {
                    return self.on_device_added(&mut st, device);
                }
                self.on_device_changed(&mut st, device);
                vec![]
            }
            BackendEvent::StreamAdded(stream) => self.on_stream_added(&mut st, stream),
            BackendEvent::StreamChanged(stream) => {
                if !st.streams.contains_key(&stream.id) {
                    return self.on_stream_added(&mut st, stream);
                }
                self.on_stream_changed(&mut st, stream);
                vec![]
            }
            BackendEvent::StreamRemoved(id) => {
                st.last_device.remove(&id);
                if st.streams.remove(&id).is_some() {
                    self.emit(Event::StreamEnded { stream_id: id });
                }
                vec![]
            }
        }
    }

    fn remember(&self, device: &Device) {
        let known = KnownDevice {
            id: device.id.clone(),
            name: device.name.clone(),
            kind: device.kind,
        };
        if let Err(e) = self.inner.store.remember_device(&known) {
            warn!(device = %device.id, "could not remember device: {e}");
        }
    }

    fn on_device_added(&self, st: &mut State, mut device: Device) -> Vec<Action> {
        device.connected = true;
        self.remember(&device);
        st.devices.insert(device.id.clone(), device.clone());
        self.emit(Event::DeviceConnected { device: device.clone() });

        // Restore: streams whose saved route points here move back, and streams
        // routed to another offline device go to the fallback if this is it.
        let mut actions = Vec::new();
        let mut restored = Vec::new();
        for stream in st.streams.values() {
            let Some(want) = st.desired_device(stream) else { continue };
            if stream.device_id.as_ref() != Some(&want) && want == device.id {
                if st.routes.get(&stream.app_id).is_some_and(|r| r.device_id == device.id) {
                    restored.push(stream.app_name.clone());
                }
                actions.push(Action::Route(stream.id.clone(), want));
            }
        }
        if !restored.is_empty() {
            self.notice(
                NoticeLevel::Info,
                format!("{} connected. Moved {} back.", device.name, join_unique(restored)),
            );
        }
        actions
    }

    fn on_device_removed(&self, st: &mut State, id: DeviceId) -> Vec<Action> {
        let Some(device) = st.devices.get_mut(&id) else { return vec![] };
        if !device.connected {
            return vec![];
        }
        device.connected = false;
        device.is_default = false;
        let name = device.name.clone();
        self.emit(Event::DeviceDisconnected { device_id: id.clone() });

        let affected: Vec<(StreamId, String)> = st
            .streams
            .values()
            .filter(|s| s.device_id.as_ref() == Some(&id) || st.last_device.get(&s.id) == Some(&id))
            .map(|s| (s.id.clone(), s.app_name.clone()))
            .collect();
        if affected.is_empty() {
            return vec![];
        }

        let fallback = st.fallback.clone().filter(|f| *f != id && st.connected(f));
        let apps = join_unique(affected.iter().map(|(_, a)| a.clone()).collect());
        match fallback {
            Some(fb) => {
                self.notice(
                    NoticeLevel::Warning,
                    format!("{name} disconnected. Moved {apps} to {}.", st.device_name(&fb)),
                );
                affected.into_iter().map(|(s, _)| Action::Route(s, fb.clone())).collect()
            }
            None => {
                self.notice(
                    NoticeLevel::Warning,
                    format!("{name} disconnected. {apps} moved to the default device."),
                );
                vec![]
            }
        }
    }

    fn on_device_changed(&self, st: &mut State, mut device: Device) {
        device.connected = true;
        let Some(old) = st.devices.insert(device.id.clone(), device.clone()) else { return };
        if old.volume != device.volume || old.muted != device.muted {
            self.emit(Event::VolumeChanged {
                target: VolumeTarget::Device(device.id.clone()),
                level: device.volume,
                muted: device.muted,
            });
        }
        if old.name != device.name || old.kind != device.kind || old.is_default != device.is_default
        {
            if old.name != device.name || old.kind != device.kind {
                self.remember(&device);
            }
            self.emit(Event::DeviceChanged { device });
        }
    }

    fn on_stream_added(&self, st: &mut State, stream: Stream) -> Vec<Action> {
        if let Some(d) = &stream.device_id {
            st.last_device.insert(stream.id.clone(), d.clone());
        }
        st.streams.insert(stream.id.clone(), stream.clone());
        self.emit(Event::StreamStarted { stream: stream.clone() });

        let mut actions = Vec::new();
        if let Some(want) = st.desired_device(&stream)
            && stream.device_id.as_ref() != Some(&want)
        {
            actions.push(Action::Route(stream.id.clone(), want));
        }
        if let Some(vol) = st.routes.get(&stream.app_id).and_then(|r| r.volume)
            && vol != stream.volume
        {
            actions.push(Action::StreamVolume(stream.id.clone(), vol));
        }
        actions
    }

    fn on_stream_changed(&self, st: &mut State, stream: Stream) {
        if let Some(d) = &stream.device_id {
            st.last_device.insert(stream.id.clone(), d.clone());
        }
        let Some(old) = st.streams.insert(stream.id.clone(), stream.clone()) else { return };
        if old.device_id != stream.device_id {
            self.emit(Event::RouteChanged {
                stream_id: stream.id.clone(),
                device_id: stream.device_id.clone(),
                volume: stream.volume,
            });
        }
        if old.volume != stream.volume || old.muted != stream.muted {
            self.emit(Event::VolumeChanged {
                target: VolumeTarget::Stream(stream.id.clone()),
                level: stream.volume,
                muted: stream.muted,
            });
        }
        if old.media != stream.media {
            self.emit(Event::TrackChanged {
                stream_id: stream.id.clone(),
                media: stream.media.clone(),
            });
        }
        if old.app_id != stream.app_id
            || old.app_name != stream.app_name
            || old.title != stream.title
            || old.icon != stream.icon
        {
            self.emit(Event::StreamChanged { stream });
        }
    }

    async fn run_actions(&self, actions: Vec<Action>) {
        for action in actions {
            let result = match &action {
                Action::Route(s, d) => self.inner.backend.route(s, d).await,
                Action::StreamVolume(s, v) => self.inner.backend.set_stream_volume(s, *v).await,
            };
            if let Err(e) = result {
                warn!(?action, "automatic action failed: {e}");
            }
        }
    }

    // ------------------------------------------------------------------
    // Commands
    // ------------------------------------------------------------------

    /// Runs a client command. `Auth` and `CreatePairing` belong to the API layer.
    pub async fn handle(&self, command: Command) -> EngineResult<()> {
        match command {
            Command::Auth { .. } => Err(EngineError::NotEngineCommand("auth")),
            Command::CreatePairing {} => Err(EngineError::NotEngineCommand("create_pairing")),
            Command::Route { stream_id, device_id } => self.route(&stream_id, &device_id).await,
            Command::Unroute { stream_id } => self.unroute(&stream_id).await,
            Command::ForgetRoute { app_id } => self.forget_route(&app_id),
            Command::SetVolume { target, level } => self.set_volume(target, level).await,
            Command::Media { stream_id, action } => self.media(&stream_id, action).await,
            Command::SetFallback { device_id } => self.set_fallback(device_id),
        }
    }

    /// Saves `app → device` for the stream's app and moves all of that app's
    /// live streams there. If the device is offline, only saves.
    pub async fn route(&self, stream_id: &StreamId, device_id: &DeviceId) -> EngineResult<()> {
        let targets = {
            let mut st = self.state();
            let stream = st
                .streams
                .get(stream_id)
                .ok_or_else(|| EngineError::UnknownStream(stream_id.clone()))?;
            let device = st
                .devices
                .get(device_id)
                .ok_or_else(|| EngineError::UnknownDevice(device_id.clone()))?;
            let (app_id, app_name) = (stream.app_id.clone(), stream.app_name.clone());
            let (connected, device_name) = (device.connected, device.name.clone());

            let route = SavedRoute {
                app_id: app_id.clone(),
                app_name: app_name.clone(),
                device_id: device_id.clone(),
                volume: st.routes.get(&app_id).and_then(|r| r.volume),
            };
            self.inner.store.save_route(&route)?;
            st.routes.insert(app_id.clone(), route);
            self.emit(Event::RoutesChanged { routes: st.routes_vec() });

            if connected {
                st.streams
                    .values()
                    .filter(|s| s.app_id == app_id && s.device_id.as_ref() != Some(device_id))
                    .map(|s| s.id.clone())
                    .collect()
            } else {
                self.notice(
                    NoticeLevel::Info,
                    format!(
                        "{device_name} is offline. {app_name} will move there when it connects."
                    ),
                );
                Vec::new()
            }
        };
        for s in targets {
            self.inner.backend.route(&s, device_id).await?;
        }
        Ok(())
    }

    /// Forgets the app's route and lets the OS put its streams on the default device.
    pub async fn unroute(&self, stream_id: &StreamId) -> EngineResult<()> {
        let targets: Vec<StreamId> = {
            let mut st = self.state();
            let app_id = st
                .streams
                .get(stream_id)
                .ok_or_else(|| EngineError::UnknownStream(stream_id.clone()))?
                .app_id
                .clone();
            if self.inner.store.delete_route(&app_id)? | st.routes.remove(&app_id).is_some() {
                self.emit(Event::RoutesChanged { routes: st.routes_vec() });
            }
            st.streams.values().filter(|s| s.app_id == app_id).map(|s| s.id.clone()).collect()
        };
        for s in targets {
            self.inner.backend.unroute(&s).await?;
        }
        Ok(())
    }

    pub fn forget_route(&self, app_id: &AppId) -> EngineResult<()> {
        let mut st = self.state();
        if self.inner.store.delete_route(app_id)? | st.routes.remove(app_id).is_some() {
            self.emit(Event::RoutesChanged { routes: st.routes_vec() });
        }
        Ok(())
    }

    pub async fn set_volume(&self, target: VolumeTarget, level: u8) -> EngineResult<()> {
        let level = clamp_level(level);
        match target {
            VolumeTarget::Stream(stream_id) => {
                {
                    let mut st = self.state();
                    let app_id = st
                        .streams
                        .get(&stream_id)
                        .ok_or_else(|| EngineError::UnknownStream(stream_id.clone()))?
                        .app_id
                        .clone();
                    // Remember the volume with the app's route, if it has one.
                    if let Some(route) = st.routes.get_mut(&app_id)
                        && route.volume != Some(level)
                    {
                        route.volume = Some(level);
                        let route = route.clone();
                        self.inner.store.save_route(&route)?;
                        self.emit(Event::RoutesChanged { routes: st.routes_vec() });
                    }
                }
                self.inner.backend.set_stream_volume(&stream_id, level).await?;
            }
            VolumeTarget::Device(device_id) => {
                {
                    let st = self.state();
                    let device = st
                        .devices
                        .get(&device_id)
                        .ok_or_else(|| EngineError::UnknownDevice(device_id.clone()))?;
                    if !device.connected {
                        return Err(EngineError::DeviceOffline(device_id));
                    }
                }
                self.inner.backend.set_device_volume(&device_id, level).await?;
            }
        }
        Ok(())
    }

    pub async fn media(&self, stream_id: &StreamId, action: MediaAction) -> EngineResult<()> {
        if !self.state().streams.contains_key(stream_id) {
            return Err(EngineError::UnknownStream(stream_id.clone()));
        }
        self.inner.backend.media(stream_id, action).await?;
        Ok(())
    }

    pub fn set_fallback(&self, device_id: Option<DeviceId>) -> EngineResult<()> {
        let mut st = self.state();
        if let Some(id) = &device_id
            && !st.devices.contains_key(id)
        {
            return Err(EngineError::UnknownDevice(id.clone()));
        }
        self.inner.store.set_fallback_device(device_id.as_ref())?;
        st.fallback = device_id.clone();
        self.emit(Event::FallbackChanged { device_id });
        Ok(())
    }
}
