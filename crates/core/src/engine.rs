// SPDX-License-Identifier: Apache-2.0
//! The routing engine: owns all routing state, enforces saved routes through the
//! backend, handles fallback/restore and broadcasts protocol events.
//!
//! A route sends an app to a *set* of devices. With several devices the backend
//! plays the app on all of them at once, kept in sync. If one member of the set
//! disconnects the app keeps playing on the others; if all of them do it moves
//! to the fallback device; when members reconnect the full set is restored.
//!
//! Locking rule: `state` is a std mutex that is never held across an `.await`.
//! Event handlers decide what to do under the lock, then run backend calls after
//! releasing it. Events are broadcast while the lock is held, so a snapshot taken
//! together with a subscription never misses or repeats an event.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::{broadcast, watch};
use tokio::time::{Duration, Instant};
use tracing::{debug, info, warn};

use crate::backend::{AudioBackend, BackendError, BackendEvent, BirthRoutes};
use crate::model::{
    AppId, Device, DeviceId, INTERNAL_DEVICE_PREFIX, Levels, MediaAction, SavedRoute, Stream, StreamId, clamp_level,
    title_key,
    normalize_devices,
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
    #[error("{0}")]
    InvalidCommand(String),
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
    /// The last non-empty device set each stream played on. Survives the unlink
    /// that happens just before a device disappears, so fallback knows what moved.
    last_devices: HashMap<StreamId, Vec<DeviceId>>,
    /// Streams routed on their own ("only this tab"): their devices win over
    /// the app's saved route. Not saved; handed over when the stream is
    /// replaced (see [`EndedPin`]).
    pins: HashMap<StreamId, Vec<DeviceId>>,
    /// Pins of streams that just ended, waiting for the stream that replaces them.
    ended_pins: Vec<EndedPin>,
    /// The last [`BirthRoutes`] sent to the backend.
    birth: BirthRoutes,
}

/// A pinned stream that ended. Browsers replace a tab's audio stream when the
/// next song of a playlist starts and after a long pause, with nothing that
/// ties the new stream to the tab: the pin goes to the stream that replaces
/// it, so the tab stays on its speaker.
struct EndedPin {
    app_id: AppId,
    /// The ended stream's title as a [`title_key`]: a pause and resume
    /// brings the same title back.
    title: Option<String>,
    devices: Vec<DeviceId>,
    ended: Instant,
}

/// A new stream of the same app this soon after a pinned one ended is its
/// replacement (the playlist's next song): Firefox takes well under a second.
const PIN_HANDOVER: Duration = Duration::from_secs(4);
/// How long an ended pin waits for its tab to come back with the same title
/// (a paused video resumed).
const PIN_KEEP: Duration = Duration::from_secs(30 * 60);

impl State {
    fn connected(&self, id: &DeviceId) -> bool {
        self.devices.get(id).is_some_and(|d| d.connected)
    }

    fn device_name(&self, id: &DeviceId) -> String {
        self.devices.get(id).map_or_else(|| id.to_string(), |d| d.name.clone())
    }

    fn device_names(&self, ids: &[DeviceId]) -> String {
        join_names(ids.iter().map(|d| self.device_name(d)).collect())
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

    fn connected_only(&self, ids: &[DeviceId]) -> Vec<DeviceId> {
        ids.iter().filter(|d| self.connected(d)).cloned().collect()
    }

    /// The connected fallback device, unless it is `except`.
    fn live_fallback(&self, except: Option<&DeviceId>) -> Option<DeviceId> {
        self.fallback.clone().filter(|f| Some(f) != except && self.connected(f))
    }

    /// The pin of the stream `stream` replaces, if any: an ended pinned stream
    /// of the same app with the same title (a resumed video), else one that
    /// ended moments ago (the playlist's next song). Oldest first.
    fn take_ended_pin(&mut self, stream: &Stream) -> Option<Vec<DeviceId>> {
        let now = Instant::now();
        self.ended_pins.retain(|p| now.duration_since(p.ended) < PIN_KEEP);
        let title = stream.title.as_deref().map(title_key);
        let same_app = |p: &EndedPin| p.app_id == stream.app_id;
        let i = self
            .ended_pins
            .iter()
            .position(|p| same_app(p) && title.is_some() && p.title == title)
            .or_else(|| {
                self.ended_pins.iter().position(|p| same_app(p) && now.duration_since(p.ended) < PIN_HANDOVER)
            })?;
        Some(self.ended_pins.remove(i).devices)
    }

    /// Where new streams should start (see [`BirthRoutes`]): the same rules
    /// the engine applies when a stream appears, worked out in advance.
    fn birth_routes(&self) -> BirthRoutes {
        let now = Instant::now();
        let place = |devices: &[DeviceId]| {
            let live = self.connected_only(devices);
            if live.is_empty() { self.live_fallback(None).map(|f| vec![f]) } else { Some(live) }
        };
        let mut b = BirthRoutes::default();
        for p in self.ended_pins.iter().filter(|p| now.duration_since(p.ended) < PIN_KEEP) {
            let Some(devices) = place(&p.devices) else { continue };
            if let Some(title) = &p.title {
                b.titles.push((p.app_id.clone(), title.clone(), devices.clone()));
            }
            let until = p.ended + PIN_HANDOVER;
            if now < until {
                b.handovers.push((p.app_id.clone(), devices, until.into_std()));
            }
        }
        for route in self.routes.values() {
            if let Some(devices) = place(&route.device_ids) {
                b.apps.push((route.app_id.clone(), devices));
            }
        }
        b
    }

    /// Updates a stream's `pinned` flag and tells clients.
    fn set_pinned(&mut self, id: &StreamId, pinned: bool, emit: impl FnOnce(Event)) {
        if let Some(stream) = self.streams.get_mut(id)
            && stream.pinned != pinned
        {
            stream.pinned = pinned;
            emit(Event::StreamChanged { stream: stream.clone() });
        }
    }

    /// The devices a stream is meant for: its own pin, else its app's saved route.
    fn route_devices(&self, stream: &Stream) -> Option<&[DeviceId]> {
        match self.pins.get(&stream.id) {
            Some(pin) => Some(pin),
            None => self.routes.get(&stream.app_id).map(|r| r.device_ids.as_slice()),
        }
    }

    /// Where a stream should play, given its pin or its app's saved route: the
    /// connected ones, else the fallback. `None` = no opinion.
    fn desired_devices(&self, stream: &Stream) -> Option<Vec<DeviceId>> {
        let wanted = self.route_devices(stream)?;
        let live = self.connected_only(wanted);
        if live.is_empty() { self.live_fallback(None).map(|f| vec![f]) } else { Some(live) }
    }

    /// The connected devices a stream plays on right now (its last known set
    /// while it is briefly unlinked).
    fn current_devices(&self, stream: &Stream) -> Vec<DeviceId> {
        let set = if stream.device_ids.is_empty() {
            self.last_devices.get(&stream.id).map(Vec::as_slice).unwrap_or_default()
        } else {
            &stream.device_ids
        };
        normalize_devices(self.connected_only(set))
    }
}

/// "A, B and C" style list with duplicates removed, keeping first-seen order.
fn join_names(mut names: Vec<String>) -> String {
    let mut seen = HashSet::new();
    names.retain(|n| seen.insert(n.clone()));
    match names.len() {
        0 => String::new(),
        1 => names.remove(0),
        n => format!("{} and {}", names[..n - 1].join(", "), names[n - 1]),
    }
}

/// Work decided under the state lock and run after it is released.
#[derive(Debug)]
enum Action {
    Route(StreamId, Vec<DeviceId>),
    /// Hand the stream back to the OS (its default device).
    Unroute(StreamId),
    StreamVolume(StreamId, u8),
}

struct Inner {
    backend: Arc<dyn AudioBackend>,
    /// Clients currently watching levels; metering runs while this is > 0.
    level_watchers: Mutex<usize>,
    store: Arc<Store>,
    state: Mutex<State>,
    events: broadcast::Sender<Event>,
}

/// One client's subscription to output levels; dropping it stops metering
/// once nobody else watches.
pub struct LevelWatch {
    inner: Arc<Inner>,
    rx: watch::Receiver<Levels>,
}

impl LevelWatch {
    /// Waits for the next change. Returns `None` if the backend stopped.
    pub async fn changed(&mut self) -> Option<Levels> {
        self.rx.changed().await.ok()?;
        Some(*self.rx.borrow_and_update())
    }
}

impl Drop for LevelWatch {
    fn drop(&mut self) {
        let mut n = self.inner.level_watchers.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.saturating_sub(1);
        if *n == 0 {
            debug!("level metering off");
            self.inner.backend.set_metering(false);
        }
    }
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
                level_watchers: Mutex::new(0),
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
                        bluetooth_adapter: None,
                        latency_ms: None,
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

    /// Start watching output levels. Metering runs while at least one
    /// [`LevelWatch`] is alive. `None` if the backend can't measure levels.
    pub fn watch_levels(&self) -> Option<LevelWatch> {
        let rx = self.inner.backend.levels()?;
        let mut n = self.inner.level_watchers.lock().unwrap_or_else(|e| e.into_inner());
        *n += 1;
        if *n == 1 {
            debug!("level metering on");
            self.inner.backend.set_metering(true);
        }
        Some(LevelWatch { inner: self.inner.clone(), rx })
    }

    /// Broadcast an event that isn't part of the routing state (e.g. a phone
    /// just paired) to every client.
    pub fn announce(&self, event: Event) {
        self.emit(event);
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
                    self.push_birth_routes();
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
        // Streams already sent somewhere by the handlers above; our view of them
        // lags until their `StreamChanged` arrives.
        let mut handled = HashSet::new();
        for ev in synthetic {
            let actions = self.on_backend_event(ev);
            handled.extend(actions.iter().filter_map(|a| match a {
                Action::Route(s, _) | Action::Unroute(s) => Some(s.clone()),
                Action::StreamVolume(..) => None,
            }));
            self.run_actions(actions).await;
        }
        // Missed events can leave a stream away from its saved route (e.g. a
        // device that left and came back while we lagged): put it back.
        let actions = {
            let st = self.state();
            st.streams
                .values()
                .filter(|s| !handled.contains(&s.id))
                .filter_map(|s| {
                    let want = st.desired_devices(s)?;
                    (st.connected_only(&s.device_ids) != want).then(|| Action::Route(s.id.clone(), want))
                })
                .collect()
        };
        self.run_actions(actions).await;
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
                st.last_devices.remove(&id);
                if let Some(devices) = st.pins.remove(&id)
                    && let Some(stream) = st.streams.get(&id)
                {
                    let ended = EndedPin {
                        app_id: stream.app_id.clone(),
                        title: stream.title.as_deref().map(title_key),
                        devices,
                        ended: Instant::now(),
                    };
                    st.ended_pins.push(ended);
                }
                if st.streams.remove(&id).is_some() {
                    self.emit(Event::StreamEnded { stream_id: id });
                }
                vec![]
            }
        }
    }

    fn remember(&self, device: &Device) {
        if device.id.as_str().starts_with(INTERNAL_DEVICE_PREFIX) {
            return;
        }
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

        // Restore: streams whose route includes this device get their full set
        // back; streams waiting on the fallback move there if this is it.
        let mut actions = Vec::new();
        let mut restored = Vec::new();
        for stream in st.streams.values() {
            let Some(want) = st.desired_devices(stream) else { continue };
            // Compare with where the stream really is: an unlinked stream is
            // nowhere, whatever it last played on.
            if want.contains(&device.id) && st.connected_only(&stream.device_ids) != want {
                if st.route_devices(stream).is_some_and(|d| d.contains(&device.id)) {
                    restored.push(stream.app_name.clone());
                }
                actions.push(Action::Route(stream.id.clone(), want));
            }
        }
        if !restored.is_empty() {
            self.notice(
                NoticeLevel::Info,
                format!("{} connected. {} is playing there again.", device.name, join_names(restored)),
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

        // Streams that played there. A group may already have reported losing
        // the member, so also count streams whose route includes the device.
        let affected: Vec<&Stream> = st
            .streams
            .values()
            .filter(|s| {
                s.device_ids.contains(&id)
                    || st.last_devices.get(&s.id).is_some_and(|l| l.contains(&id))
                    || st.route_devices(s).is_some_and(|d| d.contains(&id))
            })
            .collect();

        let mut actions = Vec::new();
        let mut kept: Vec<(String, Vec<DeviceId>)> = Vec::new();
        let mut moved_to_fallback = Vec::new();
        let mut to_default = Vec::new();
        let fallback = st.live_fallback(Some(&id));
        for stream in affected {
            let current = st.current_devices(stream);
            let want = st.desired_devices(stream).or_else(|| fallback.clone().map(|f| vec![f]));
            match want {
                // Still has other connected members of its set: keeps playing there.
                Some(w) if st.route_devices(stream).is_some_and(|d| d.iter().any(|d| w.contains(d))) => {
                    if current != w {
                        actions.push(Action::Route(stream.id.clone(), w.clone()));
                    }
                    kept.push((stream.app_name.clone(), w));
                }
                Some(w) => {
                    actions.push(Action::Route(stream.id.clone(), w));
                    moved_to_fallback.push(stream.app_name.clone());
                }
                // Nowhere left to play. A group stream would stay on its silent
                // group sink, so hand it back to the OS explicitly.
                None if current.is_empty() => {
                    actions.push(Action::Unroute(stream.id.clone()));
                    to_default.push(stream.app_name.clone());
                }
                None => kept.push((stream.app_name.clone(), current)),
            }
        }

        let mut seen_apps = HashSet::new();
        kept.retain(|(app, _)| seen_apps.insert(app.clone()));
        for (app, devices) in &kept {
            self.notice(
                NoticeLevel::Warning,
                format!("{name} disconnected. {app} keeps playing on {}.", st.device_names(devices)),
            );
        }
        if !moved_to_fallback.is_empty()
            && let Some(fb) = &fallback
        {
            self.notice(
                NoticeLevel::Warning,
                format!("{name} disconnected. Moved {} to {}.", join_names(moved_to_fallback), st.device_name(fb)),
            );
        }
        if !to_default.is_empty() {
            self.notice(
                NoticeLevel::Warning,
                format!("{name} disconnected. {} moved to the default device.", join_names(to_default)),
            );
        }
        actions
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
        if old.name != device.name
            || old.kind != device.kind
            || old.is_default != device.is_default
            || old.bluetooth_adapter != device.bluetooth_adapter
            || old.latency_ms != device.latency_ms
        {
            if old.name != device.name || old.kind != device.kind {
                self.remember(&device);
            }
            self.emit(Event::DeviceChanged { device });
        }
    }

    fn on_stream_added(&self, st: &mut State, mut stream: Stream) -> Vec<Action> {
        if !st.pins.contains_key(&stream.id)
            && let Some(devices) = st.take_ended_pin(&stream)
        {
            debug!(stream = %stream.id, app = %stream.app_name, "pin handed over to the replacing stream");
            st.pins.insert(stream.id.clone(), devices);
        }
        stream.pinned = st.pins.contains_key(&stream.id);
        if !stream.device_ids.is_empty() {
            st.last_devices.insert(stream.id.clone(), stream.device_ids.clone());
        }
        st.streams.insert(stream.id.clone(), stream.clone());
        self.emit(Event::StreamStarted { stream: stream.clone() });

        let mut actions = Vec::new();
        if let Some(want) = st.desired_devices(&stream)
            && normalize_devices(stream.device_ids.clone()) != want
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

    fn on_stream_changed(&self, st: &mut State, mut stream: Stream) {
        stream.pinned = st.pins.contains_key(&stream.id);
        if !stream.device_ids.is_empty() {
            st.last_devices.insert(stream.id.clone(), stream.device_ids.clone());
        }
        let Some(old) = st.streams.insert(stream.id.clone(), stream.clone()) else { return };
        if old.device_ids != stream.device_ids {
            self.emit(Event::RouteChanged {
                stream_id: stream.id.clone(),
                device_ids: stream.device_ids.clone(),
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
            || old.pinned != stream.pinned
        {
            self.emit(Event::StreamChanged { stream });
        }
    }

    async fn run_actions(&self, actions: Vec<Action>) {
        for action in actions {
            let result = match &action {
                Action::Route(s, d) => self.inner.backend.route(s, d).await,
                Action::Unroute(s) => self.inner.backend.unroute(s).await,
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
        let result = self.handle_inner(command).await;
        self.push_birth_routes();
        result
    }

    /// Boom Box is quitting: lets the backend give back what it borrowed.
    pub async fn shutdown(&self) {
        self.inner.backend.shutdown().await;
    }

    /// Tells the backend where new streams should start, when that changed.
    fn push_birth_routes(&self) {
        let routes = {
            let mut st = self.state();
            let routes = st.birth_routes();
            if routes == st.birth {
                return;
            }
            st.birth = routes.clone();
            routes
        };
        self.inner.backend.set_birth_routes(routes);
    }

    async fn handle_inner(&self, command: Command) -> EngineResult<()> {
        match command {
            Command::Auth { .. } => Err(EngineError::NotEngineCommand("auth")),
            Command::CreatePairing {} => Err(EngineError::NotEngineCommand("create_pairing")),
            Command::WatchLevels { .. } => Err(EngineError::NotEngineCommand("watch_levels")),
            Command::AllowPhones {} => Err(EngineError::NotEngineCommand("allow_phones")),
            Command::AnswerPairRequest { .. } => Err(EngineError::NotEngineCommand("answer_pair_request")),
            Command::Route { stream_id, device_ids, only_stream: Some(true) } => {
                self.route_stream(&stream_id, &device_ids).await
            }
            Command::Route { stream_id, device_ids, .. } => self.route(&stream_id, &device_ids).await,
            Command::Unroute { stream_id } => self.unroute(&stream_id).await,
            Command::ForgetRoute { app_id } => self.forget_route(&app_id),
            Command::SetVolume { target, level } => self.set_volume(target, level).await,
            Command::Media { stream_id, action } => self.media(&stream_id, action).await,
            Command::SetFallback { device_id } => self.set_fallback(device_id).await,
        }
    }

    /// Saves `app → devices` for the stream's app and moves all of that app's
    /// live streams to the connected ones. Offline devices join when they connect.
    pub async fn route(&self, stream_id: &StreamId, device_ids: &[DeviceId]) -> EngineResult<()> {
        let device_ids = normalize_devices(device_ids.to_vec());
        if device_ids.is_empty() {
            return Err(EngineError::InvalidCommand("pick at least one device".into()));
        }
        let (targets, live) = {
            let mut st = self.state();
            let stream = st
                .streams
                .get(stream_id)
                .ok_or_else(|| EngineError::UnknownStream(stream_id.clone()))?;
            if let Some(unknown) = device_ids.iter().find(|d| !st.devices.contains_key(*d)) {
                return Err(EngineError::UnknownDevice(unknown.clone()));
            }
            let (app_id, app_name) = (stream.app_id.clone(), stream.app_name.clone());

            let route = SavedRoute {
                app_id: app_id.clone(),
                app_name: app_name.clone(),
                device_ids: device_ids.clone(),
                volume: st.routes.get(&app_id).and_then(|r| r.volume),
            };
            self.inner.store.save_route(&route)?;
            st.routes.insert(app_id.clone(), route);
            self.emit(Event::RoutesChanged { routes: st.routes_vec() });

            let live = st.connected_only(&device_ids);
            let offline: Vec<DeviceId> =
                device_ids.iter().filter(|d| !live.contains(d)).cloned().collect();
            if !offline.is_empty() {
                let (verb, pronoun) = if offline.len() == 1 { ("is", "it connects") } else { ("are", "they connect") };
                let also = if live.is_empty() { "" } else { " also" };
                self.notice(
                    NoticeLevel::Info,
                    format!(
                        "{} {verb} offline. {app_name} will{also} play there when {pronoun}.",
                        st.device_names(&offline)
                    ),
                );
            }
            // Always (re)apply: our view of where a stream is may lag behind a
            // route sent a moment ago, and the backend treats repeats as no-ops.
            // The stream routed here follows its app again; tabs routed on
            // their own keep their pins.
            if st.pins.remove(stream_id).is_some() {
                st.set_pinned(stream_id, false, |e| self.emit(e));
            }
            let targets: Vec<StreamId> = if live.is_empty() {
                Vec::new()
            } else {
                st.streams
                    .values()
                    .filter(|s| s.app_id == app_id && !st.pins.contains_key(&s.id))
                    .map(|s| s.id.clone())
                    .collect()
            };
            (targets, live)
        };
        for s in targets {
            self.inner.backend.route(&s, &live).await?;
        }
        Ok(())
    }

    /// Moves just this stream (e.g. one browser tab of several) and pins it
    /// there, without saving anything: the app's saved route and its other
    /// streams stay as they are. Fallback and restore apply to the pin as to
    /// an app route, until the stream ends.
    pub async fn route_stream(&self, stream_id: &StreamId, device_ids: &[DeviceId]) -> EngineResult<()> {
        let device_ids = normalize_devices(device_ids.to_vec());
        if device_ids.is_empty() {
            return Err(EngineError::InvalidCommand("pick at least one device".into()));
        }
        let live = {
            let mut st = self.state();
            if !st.streams.contains_key(stream_id) {
                return Err(EngineError::UnknownStream(stream_id.clone()));
            }
            if let Some(unknown) = device_ids.iter().find(|d| !st.devices.contains_key(*d)) {
                return Err(EngineError::UnknownDevice(unknown.clone()));
            }
            st.pins.insert(stream_id.clone(), device_ids.clone());
            st.set_pinned(stream_id, true, |e| self.emit(e));
            let live = st.connected_only(&device_ids);
            if live.len() < device_ids.len() {
                let offline: Vec<DeviceId> = device_ids.iter().filter(|d| !live.contains(d)).cloned().collect();
                self.notice(
                    NoticeLevel::Info,
                    format!("{} is offline. This stream joins it when it connects.", st.device_names(&offline)),
                );
            }
            live
        };
        if !live.is_empty() {
            self.inner.backend.route(stream_id, &live).await?;
        }
        Ok(())
    }

    /// Forgets the app's route and lets the OS put its streams on the default device.
    pub async fn unroute(&self, stream_id: &StreamId) -> EngineResult<()> {
        // A stream routed on its own goes back to following its app.
        let unpinned = {
            let mut st = self.state();
            if st.pins.remove(stream_id).is_some() {
                st.set_pinned(stream_id, false, |e| self.emit(e));
                let stream = st.streams.get(stream_id).cloned();
                Some(stream.and_then(|s| st.desired_devices(&s)))
            } else {
                None
            }
        };
        if let Some(want) = unpinned {
            return match want {
                Some(devices) => Ok(self.inner.backend.route(stream_id, &devices).await?),
                None => Ok(self.inner.backend.unroute(stream_id).await?),
            };
        }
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
            st.streams
                .values()
                .filter(|s| s.app_id == app_id && !st.pins.contains_key(&s.id))
                .map(|s| s.id.clone())
                .collect()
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

    pub async fn set_fallback(&self, device_id: Option<DeviceId>) -> EngineResult<()> {
        let actions = {
            let mut st = self.state();
            if let Some(id) = &device_id
                && !st.devices.contains_key(id)
            {
                return Err(EngineError::UnknownDevice(id.clone()));
            }
            self.inner.store.set_fallback_device(device_id.as_ref())?;
            st.fallback = device_id.clone();
            self.emit(Event::FallbackChanged { device_id });

            // Apps whose saved devices are all offline belong on the new fallback.
            match st.live_fallback(None) {
                None => Vec::new(),
                Some(fb) => st
                    .streams
                    .values()
                    .filter(|s| {
                        st.route_devices(s).is_some_and(|d| st.connected_only(d).is_empty())
                            && st.connected_only(&s.device_ids) != [fb.clone()]
                    })
                    .map(|s| Action::Route(s.id.clone(), vec![fb.clone()]))
                    .collect(),
            }
        };
        self.run_actions(actions).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, Engine, join_names};

    /// The API layer spawns command handling, so it must stay `Send` (no state
    /// guard held across an `.await`). Compile-time check only.
    #[allow(dead_code)]
    fn handle_future_is_send(engine: &Engine) {
        fn is_send<T: Send>(_: &T) {}
        is_send(&engine.handle(Command::SetFallback { device_id: None }));
    }

    #[test]
    fn names_read_naturally() {
        let n = |v: &[&str]| join_names(v.iter().map(|s| s.to_string()).collect());
        assert_eq!(n(&[]), "");
        assert_eq!(n(&["A"]), "A");
        assert_eq!(n(&["A", "B"]), "A and B");
        assert_eq!(n(&["A", "B", "A", "C"]), "A, B and C");
    }
}
