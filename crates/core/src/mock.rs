// SPDX-License-Identifier: Apache-2.0
//! In-memory fake backend for tests, demos and UI work without audio hardware.
//!
//! It mimics PipeWire + WirePlumber closely enough for the engine: when a device
//! disappears its streams are first unlinked, then the device goes away, then
//! the streams are relinked to the default device. A stream routed to several
//! devices behaves like a PipeWire combine-stream group: it loses a member that
//! disconnects, keeps playing on the rest, and gets the member back when it
//! reconnects.

use std::sync::Mutex;

use async_trait::async_trait;
use tokio::sync::broadcast;

use crate::backend::{AudioBackend, BackendError, BackendEvent, BackendResult};
use crate::model::{
    Device, DeviceId, DeviceKind, MediaAction, MediaInfo, PlaybackState, Stream, StreamId,
    clamp_level,
};

#[derive(Default)]
struct MockState {
    devices: Vec<Device>,
    streams: Vec<Stream>,
    next_stream: u32,
    /// Streams routed to a group of 2+ devices, and that group.
    groups: std::collections::HashMap<StreamId, Vec<DeviceId>>,
}

impl MockState {
    fn default_device(&self) -> Option<DeviceId> {
        self.devices.iter().find(|d| d.is_default).or(self.devices.first()).map(|d| d.id.clone())
    }
}

pub struct MockBackend {
    state: Mutex<MockState>,
    events: broadcast::Sender<BackendEvent>,
}

impl Default for MockBackend {
    fn default() -> Self {
        Self::new()
    }
}

/// Builds a connected device for tests and the demo.
pub fn device(id: &str, name: &str, kind: DeviceKind) -> Device {
    Device {
        id: id.into(),
        name: name.into(),
        kind,
        connected: true,
        is_default: false,
        volume: 80,
        muted: false,
        bluetooth_adapter: (kind == DeviceKind::Bluetooth).then(|| "hci0".to_owned()),
        latency_ms: match kind {
            DeviceKind::Bluetooth => Some(150),
            DeviceKind::Network => Some(2000),
            _ => Some(20),
        },
    }
}

impl MockBackend {
    pub fn new() -> Self {
        Self { state: Mutex::new(MockState::default()), events: broadcast::channel(256).0 }
    }

    /// Three devices and three playing apps, for `boomboxd --backend mock`.
    pub fn demo() -> Self {
        let b = Self::new();
        let mut speakers = device("alsa_output.pci-0000_00_1f.3.analog-stereo", "Speakers", DeviceKind::Wired);
        speakers.is_default = true;
        b.add_device(speakers);
        b.add_device(device("bluez_output.AA_BB_CC_DD_EE_01.1", "JBL Flip 6", DeviceKind::Bluetooth));
        b.add_device(device("alsa_output.usb-Schiit_Modi-00.analog-stereo", "USB DAC", DeviceKind::Usb));
        b.add_device(device("bluez_output.AA_BB_CC_DD_EE_02.1", "Sony WH-1000XM4", DeviceKind::Bluetooth));
        b.add_device(device("raop_sink.Living-Room.local.192.168.1.40.7000", "Living Room (AirPlay)", DeviceKind::Network));
        b.add_stream("spotify", "Spotify", Some(media("Midnight City", "M83", true)));
        b.add_stream("firefox", "Firefox", Some(media("Lo-fi beats to relax to", "YouTube", true)));
        b.add_stream("steam_app_1091500", "Cyberpunk 2077", None);
        b
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MockState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, ev: BackendEvent) {
        let _ = self.events.send(ev);
    }

    pub fn add_device(&self, device: Device) {
        let mut st = self.lock();
        st.devices.retain(|d| d.id != device.id);
        st.devices.push(device.clone());
        self.send(BackendEvent::DeviceAdded(device.clone()));
        // Groups that include this device pick it up again.
        let groups = st.groups.clone();
        for s in st.streams.iter_mut() {
            if groups.get(&s.id).is_some_and(|g| g.contains(&device.id))
                && !s.device_ids.contains(&device.id)
            {
                s.device_ids.push(device.id.clone());
                s.device_ids.sort();
                let _ = self.events.send(BackendEvent::StreamChanged(s.clone()));
            }
        }
    }

    /// Unlinks the device's streams, removes it, relinks them to the default.
    pub fn remove_device(&self, id: &DeviceId) {
        let mut st = self.lock();
        let Some(pos) = st.devices.iter().position(|d| &d.id == id) else { return };
        let was_default = st.devices[pos].is_default;
        for s in st.streams.iter_mut().filter(|s| s.device_ids.contains(id)) {
            s.device_ids.retain(|d| d != id);
            let _ = self.events.send(BackendEvent::StreamChanged(s.clone()));
        }
        st.devices.remove(pos);
        self.send(BackendEvent::DeviceRemoved(id.clone()));
        if was_default && let Some(first) = st.devices.first_mut() {
            first.is_default = true;
            let _ = self.events.send(BackendEvent::DeviceChanged(first.clone()));
        }
        let default = st.default_device();
        let groups = st.groups.clone();
        for s in st.streams.iter_mut().filter(|s| s.device_ids.is_empty()) {
            // An empty group stays on its (silent) group sink, like PipeWire.
            if groups.contains_key(&s.id) {
                continue;
            }
            s.device_ids = default.clone().into_iter().collect();
            let _ = self.events.send(BackendEvent::StreamChanged(s.clone()));
        }
    }

    /// Starts a stream on the default device and returns its id.
    pub fn add_stream(&self, app_id: &str, app_name: &str, media: Option<MediaInfo>) -> StreamId {
        let mut st = self.lock();
        st.next_stream += 1;
        let id = StreamId(format!("mock-{}", st.next_stream));
        let stream = Stream {
            id: id.clone(),
            app_id: app_id.into(),
            app_name: app_name.into(),
            title: None,
            icon: None,
            device_ids: st.default_device().into_iter().collect(),
            volume: 100,
            muted: false,
            media,
        };
        st.streams.push(stream.clone());
        self.send(BackendEvent::StreamAdded(stream));
        id
    }

    pub fn remove_stream(&self, id: &StreamId) {
        let mut st = self.lock();
        st.streams.retain(|s| &s.id != id);
        self.send(BackendEvent::StreamRemoved(id.clone()));
    }

    /// The stream as the backend sees it right now.
    pub fn stream(&self, id: &StreamId) -> Option<Stream> {
        self.lock().streams.iter().find(|s| &s.id == id).cloned()
    }

    fn update_stream(
        &self,
        id: &StreamId,
        f: impl FnOnce(&mut Stream) -> BackendResult<()>,
    ) -> BackendResult<()> {
        let mut st = self.lock();
        let s = st
            .streams
            .iter_mut()
            .find(|s| &s.id == id)
            .ok_or_else(|| BackendError::UnknownStream(id.clone()))?;
        f(s)?;
        let s = s.clone();
        self.send(BackendEvent::StreamChanged(s));
        Ok(())
    }
}

/// Builds media info for tests and the demo.
pub fn media(title: &str, artist: &str, playing: bool) -> MediaInfo {
    MediaInfo {
        title: Some(title.into()),
        artist: Some(artist.into()),
        album: None,
        artwork_url: None,
        state: if playing { PlaybackState::Playing } else { PlaybackState::Paused },
        can_play: true,
        can_pause: true,
        can_next: true,
        can_previous: true,
    }
}

#[async_trait]
impl AudioBackend for MockBackend {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn subscribe(&self) -> broadcast::Receiver<BackendEvent> {
        self.events.subscribe()
    }

    async fn devices(&self) -> BackendResult<Vec<Device>> {
        Ok(self.lock().devices.clone())
    }

    async fn streams(&self) -> BackendResult<Vec<Stream>> {
        Ok(self.lock().streams.clone())
    }

    async fn route(&self, stream: &StreamId, devices: &[DeviceId]) -> BackendResult<()> {
        {
            let mut st = self.lock();
            if devices.is_empty() {
                return Err(BackendError::Other("no devices".into()));
            }
            if let Some(missing) = devices.iter().find(|id| !st.devices.iter().any(|d| &d.id == *id)) {
                return Err(BackendError::UnknownDevice(missing.clone()));
            }
            if devices.len() > 1 {
                st.groups.insert(stream.clone(), devices.to_vec());
            } else {
                st.groups.remove(stream);
            }
        }
        self.update_stream(stream, |s| {
            s.device_ids = crate::model::normalize_devices(devices.to_vec());
            Ok(())
        })
    }

    async fn unroute(&self, stream: &StreamId) -> BackendResult<()> {
        let default = {
            let mut st = self.lock();
            st.groups.remove(stream);
            st.default_device()
        };
        self.update_stream(stream, |s| {
            s.device_ids = default.into_iter().collect();
            Ok(())
        })
    }

    async fn set_stream_volume(&self, stream: &StreamId, level: u8) -> BackendResult<()> {
        self.update_stream(stream, |s| {
            s.volume = clamp_level(level);
            Ok(())
        })
    }

    async fn set_device_volume(&self, device: &DeviceId, level: u8) -> BackendResult<()> {
        let mut st = self.lock();
        let d = st
            .devices
            .iter_mut()
            .find(|d| &d.id == device)
            .ok_or_else(|| BackendError::UnknownDevice(device.clone()))?;
        d.volume = clamp_level(level);
        let d = d.clone();
        self.send(BackendEvent::DeviceChanged(d));
        Ok(())
    }

    async fn media(&self, stream: &StreamId, action: MediaAction) -> BackendResult<()> {
        self.update_stream(stream, |s| {
            let m = s
                .media
                .as_mut()
                .ok_or_else(|| BackendError::Unsupported("this app has no media controls".into()))?;
            m.state = match (action, m.state) {
                (MediaAction::Play, _) => PlaybackState::Playing,
                (MediaAction::Pause, _) => PlaybackState::Paused,
                (MediaAction::PlayPause, PlaybackState::Playing) => PlaybackState::Paused,
                (MediaAction::PlayPause, _) => PlaybackState::Playing,
                (MediaAction::Next | MediaAction::Previous, st) => st,
            };
            if matches!(action, MediaAction::Next | MediaAction::Previous) {
                m.title = Some(format!("{} ({action:?})", m.title.as_deref().unwrap_or("Track")));
            }
            Ok(())
        })
    }
}
