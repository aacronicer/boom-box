// SPDX-License-Identifier: Apache-2.0
//! The pure half of the Windows backend: raw snapshots from WASAPI and SMTC
//! turned into the core's devices and streams, and successive models diffed
//! into [`BackendEvent`]s. No Windows calls, so it is unit-tested directly.

use std::collections::BTreeMap;

use boombox_core::BackendEvent;
use boombox_core::model::{Device, DeviceId, DeviceKind, MediaInfo, Stream, StreamId, normalize_devices};

/// `EndpointFormFactor` values (mmdeviceapi.h).
pub mod form_factor {
    pub const REMOTE_NETWORK_DEVICE: u32 = 0;
    pub const SPEAKERS: u32 = 1;
    pub const LINE_LEVEL: u32 = 2;
    pub const HEADPHONES: u32 = 3;
    pub const HEADSET: u32 = 5;
    pub const HANDSET: u32 = 6;
    pub const SPDIF: u32 = 8;
    pub const DIGITAL_AUDIO_DISPLAY_DEVICE: u32 = 9;
}

/// One active render endpoint as WASAPI reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct RawDevice {
    /// The endpoint id, e.g. `{0.0.0.00000000}.{5a1e…}`. Stable across reconnects.
    pub id: String,
    pub name: String,
    /// `PKEY_AudioEndpoint_FormFactor`.
    pub form_factor: Option<u32>,
    /// `PKEY_Device_EnumeratorName` of the endpoint's device: `HDAUDIO`,
    /// `USB`, `BTHENUM`, `BTHHFENUM`, `ROOT`, …
    pub enumerator: Option<String>,
    /// 0.0–1.0, the scalar the Windows volume slider shows.
    pub volume: f32,
    pub muted: bool,
}

/// One audio session (an app's stream on one endpoint).
#[derive(Debug, Clone, PartialEq)]
pub struct RawSession {
    pub device_id: String,
    pub pid: u32,
    /// `AudioSessionStateActive`: the app is playing right now.
    pub active: bool,
    /// `IAudioSessionControl::GetDisplayName`; often empty or an `@resource` string.
    pub display_name: Option<String>,
    pub volume: f32,
    pub muted: bool,
}

/// What we know about the process behind a session.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcInfo {
    /// Full path of the executable.
    pub exe_path: Option<String>,
    /// The executable's version-info `FileDescription`, e.g. "Google Chrome".
    pub description: Option<String>,
    /// Packaged (Store) apps: the AppUserModelID, which SMTC reports as the source.
    pub aumid: Option<String>,
    /// Firefox: the AppUserModelID it registers under `TaskBarIDs` for its
    /// install directory, which is what SMTC reports for it.
    pub taskbar_id: Option<String>,
}

/// Everything the audio thread saw in one scan.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AudioSnapshot {
    pub devices: Vec<RawDevice>,
    pub default_device: Option<String>,
    pub sessions: Vec<RawSession>,
    pub procs: BTreeMap<u32, ProcInfo>,
    /// Apps Boom Box is moving right now, and where to: while Windows moves
    /// an app, its old session stays active next to the new one for a moment.
    pub moving: BTreeMap<u32, String>,
    /// Apps playing on several devices: the endpoints playing Boom Box's copy.
    pub copies: BTreeMap<u32, Vec<String>>,
}

/// One SMTC media session.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaSession {
    /// `SourceAppUserModelId`: `Spotify.exe`, `Chrome`, `MSEdge`, a Store
    /// app's AUMID, Firefox's install hash…
    pub source: String,
    pub media: MediaInfo,
}

/// How the backend finds a stream's process and media session again.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamMeta {
    pub pid: u32,
    /// The [`MediaSession::source`] merged into this stream, if any.
    pub media_source: Option<String>,
}

/// The model as the core sees it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub devices: BTreeMap<DeviceId, Device>,
    pub streams: BTreeMap<StreamId, Stream>,
    pub meta: BTreeMap<StreamId, StreamMeta>,
}

pub fn level_from_scalar(v: f32) -> u8 {
    if !v.is_finite() {
        return 0;
    }
    (v * 100.0).round().clamp(0.0, 100.0) as u8
}

pub fn scalar_from_level(level: u8) -> f32 {
    f32::from(level.min(100)) / 100.0
}

pub fn device_kind(form_factor: Option<u32>, enumerator: Option<&str>) -> DeviceKind {
    use form_factor::*;
    let en = enumerator.unwrap_or("").to_ascii_uppercase();
    if en.starts_with("BTH") {
        // BTHENUM (A2DP), BTHHFENUM (hands-free), BTHLEDEVICE (LE Audio)
        return DeviceKind::Bluetooth;
    }
    if en == "USB" {
        return DeviceKind::Usb;
    }
    match form_factor {
        Some(DIGITAL_AUDIO_DISPLAY_DEVICE) => DeviceKind::Hdmi,
        Some(REMOTE_NETWORK_DEVICE) => DeviceKind::Network,
        // Software devices (virtual cables, Steam streaming speakers…).
        _ if en == "ROOT" || en == "SWD" => DeviceKind::Virtual,
        Some(SPEAKERS | LINE_LEVEL | HEADPHONES | HEADSET | HANDSET | SPDIF) => DeviceKind::Wired,
        _ => DeviceKind::Other,
    }
}

fn exe_file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn exe_stem(path: &str) -> String {
    let name = exe_file_name(path);
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem,
        _ => name,
    };
    stem.to_lowercase()
}

/// The saved-route key for a process: its executable name, lowercase,
/// without `.exe` (`spotify`, `chrome`, `firefox`), so it lines up with the
/// app ids the Linux backend uses for the same apps.
pub fn app_id(pid: u32, proc: Option<&ProcInfo>) -> String {
    match proc.and_then(|p| p.exe_path.as_deref()) {
        Some(path) if !exe_stem(path).is_empty() => exe_stem(path),
        _ => format!("pid-{pid}"),
    }
}

fn usable_display_name(name: Option<&str>) -> Option<&str> {
    // `@%SystemRoot%\System32\…dll,-1234` names a string resource; not worth resolving.
    name.map(str::trim).filter(|n| !n.is_empty() && !n.starts_with('@'))
}

pub fn app_name(pid: u32, proc: Option<&ProcInfo>, display_name: Option<&str>) -> String {
    if let Some(d) = proc.and_then(|p| p.description.as_deref()).map(str::trim).filter(|d| !d.is_empty()) {
        return d.to_owned();
    }
    if let Some(d) = usable_display_name(display_name) {
        return d.to_owned();
    }
    match proc.and_then(|p| p.exe_path.as_deref()) {
        Some(path) => {
            let name = exe_file_name(path);
            name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name).to_owned()
        }
        None => format!("Process {pid}"),
    }
}

/// The names SMTC may use for this process, lowercase.
fn media_keys(proc: Option<&ProcInfo>) -> Vec<String> {
    let Some(p) = proc else { return Vec::new() };
    let mut keys = Vec::new();
    if let Some(a) = &p.aumid {
        keys.push(a.to_lowercase());
    }
    if let Some(t) = &p.taskbar_id {
        keys.push(t.to_lowercase());
    }
    if let Some(path) = &p.exe_path {
        keys.push(exe_file_name(path).to_lowercase());
        keys.push(exe_stem(path));
    }
    keys
}

/// Does SMTC source `source` belong to a process with these keys?
fn media_matches(source: &str, keys: &[String]) -> bool {
    let s = source.to_lowercase();
    let stem = s.strip_suffix(".exe").unwrap_or(&s);
    keys.iter().any(|k| *k == s || *k == stem)
}

/// The media session that best describes this process: a playing one first.
fn find_media<'a>(proc: Option<&ProcInfo>, media: &'a [MediaSession]) -> Option<&'a MediaSession> {
    use boombox_core::model::PlaybackState;
    let keys = media_keys(proc);
    if keys.is_empty() {
        return None;
    }
    let mut matching = media.iter().filter(|m| media_matches(&m.source, &keys));
    let first = matching.next()?;
    if first.media.state == PlaybackState::Playing {
        return Some(first);
    }
    Some(matching.find(|m| m.media.state == PlaybackState::Playing).unwrap_or(first))
}

impl Model {
    /// One stream per process with sessions. A process plays on the endpoints
    /// where its sessions are active; while it is silent, on the endpoints
    /// where it holds (inactive) sessions.
    pub fn build(audio: &AudioSnapshot, media: &[MediaSession]) -> Self {
        let devices: BTreeMap<DeviceId, Device> = audio
            .devices
            .iter()
            .map(|d| {
                let device = Device {
                    id: DeviceId::new(&d.id),
                    name: d.name.clone(),
                    kind: device_kind(d.form_factor, d.enumerator.as_deref()),
                    connected: true,
                    is_default: audio.default_device.as_deref() == Some(d.id.as_str()),
                    volume: level_from_scalar(d.volume),
                    muted: d.muted,
                    // Windows has no cheap way to tell which radio a Bluetooth
                    // device uses; most PCs have only one.
                    bluetooth_adapter: None,
                    latency_ms: None,
                };
                (device.id.clone(), device)
            })
            .collect();

        let mut by_pid: BTreeMap<u32, Vec<&RawSession>> = BTreeMap::new();
        for s in &audio.sessions {
            if devices.contains_key(&DeviceId::new(&s.device_id)) {
                by_pid.entry(s.pid).or_default().push(s);
            }
        }

        let mut streams = BTreeMap::new();
        let mut meta = BTreeMap::new();
        for (pid, sessions) in by_pid {
            let proc = audio.procs.get(&pid);
            let any_active = sessions.iter().any(|s| s.active);
            let mut playing: Vec<&RawSession> =
                sessions.iter().copied().filter(|s| s.active || !any_active).collect();
            // While Windows moves an app, its old session stays active for a
            // moment next to the new one; report where it is going. After
            // that, report every device it really plays on.
            let target = audio.moving.get(&pid);
            if playing.len() > 1
                && let Some(t) = target
                && playing.iter().any(|s| s.device_id == *t)
            {
                playing.retain(|s| s.device_id == *t);
            }
            let copies = audio.copies.get(&pid).into_iter().flatten();
            let device_ids = normalize_devices(
                playing.iter().map(|s| DeviceId::new(&s.device_id)).chain(copies.map(DeviceId::new)).collect(),
            );
            // Volume of the session that is playing (they move together when set).
            let lead = playing[0];
            let display_name = sessions.iter().find_map(|s| usable_display_name(s.display_name.as_deref()));
            let app_name = app_name(pid, proc, display_name);
            let found = find_media(proc, media);
            let id = StreamId::new(pid.to_string());
            streams.insert(
                id.clone(),
                Stream {
                    id: id.clone(),
                    app_id: app_id(pid, proc).into(),
                    title: display_name.filter(|d| *d != app_name).map(str::to_owned),
                    app_name,
                    icon: None,
                    device_ids,
                    volume: level_from_scalar(lead.volume),
                    muted: lead.muted,
                    media: found.map(|m| m.media.clone()),
                    pinned: false,
                },
            );
            meta.insert(id, StreamMeta { pid, media_source: found.map(|m| m.source.clone()) });
        }
        Self { devices, streams, meta }
    }

    /// Events that take `old` to `new`, in an order the engine handles well:
    /// devices appear first, streams change, devices disappear last.
    pub fn diff(old: &Model, new: &Model) -> Vec<BackendEvent> {
        let mut events = Vec::new();
        for (id, d) in &new.devices {
            match old.devices.get(id) {
                None => events.push(BackendEvent::DeviceAdded(d.clone())),
                Some(o) if o != d => events.push(BackendEvent::DeviceChanged(d.clone())),
                Some(_) => {}
            }
        }
        for id in old.streams.keys() {
            if !new.streams.contains_key(id) {
                events.push(BackendEvent::StreamRemoved(id.clone()));
            }
        }
        for (id, s) in &new.streams {
            match old.streams.get(id) {
                None => events.push(BackendEvent::StreamAdded(s.clone())),
                Some(o) if o != s => events.push(BackendEvent::StreamChanged(s.clone())),
                Some(_) => {}
            }
        }
        for id in old.devices.keys() {
            if !new.devices.contains_key(id) {
                events.push(BackendEvent::DeviceRemoved(id.clone()));
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use boombox_core::mock;

    const SPEAKERS: &str = "{0.0.0.00000000}.{aaaa}";
    const BUDS: &str = "{0.0.0.00000000}.{bbbb}";

    fn dev(id: &str, name: &str, ff: u32, en: &str) -> RawDevice {
        RawDevice {
            id: id.into(),
            name: name.into(),
            form_factor: Some(ff),
            enumerator: Some(en.into()),
            volume: 0.5,
            muted: false,
        }
    }

    fn session(device: &str, pid: u32, active: bool) -> RawSession {
        RawSession { device_id: device.into(), pid, active, display_name: None, volume: 1.0, muted: false }
    }

    fn proc(path: &str, description: &str) -> ProcInfo {
        ProcInfo { exe_path: Some(path.into()), description: Some(description.into()), ..Default::default() }
    }

    fn snapshot() -> AudioSnapshot {
        AudioSnapshot {
            devices: vec![
                dev(SPEAKERS, "Speakers (Realtek)", form_factor::SPEAKERS, "HDAUDIO"),
                dev(BUDS, "Airbass", form_factor::HEADPHONES, "BTHENUM"),
            ],
            default_device: Some(SPEAKERS.into()),
            sessions: vec![session(SPEAKERS, 42, true)],
            procs: [(42, proc(r"C:\Users\a\AppData\Roaming\Spotify\Spotify.exe", "Spotify"))].into(),
            moving: BTreeMap::new(),
            copies: BTreeMap::new(),
        }
    }

    #[test]
    fn kinds() {
        use form_factor::*;
        assert_eq!(device_kind(Some(HEADPHONES), Some("BTHENUM")), DeviceKind::Bluetooth);
        assert_eq!(device_kind(Some(HEADSET), Some("BTHHFENUM")), DeviceKind::Bluetooth);
        assert_eq!(device_kind(Some(SPEAKERS), Some("USB")), DeviceKind::Usb);
        assert_eq!(device_kind(Some(DIGITAL_AUDIO_DISPLAY_DEVICE), Some("HDAUDIO")), DeviceKind::Hdmi);
        assert_eq!(device_kind(Some(SPEAKERS), Some("HDAUDIO")), DeviceKind::Wired);
        assert_eq!(device_kind(Some(SPEAKERS), Some("ROOT")), DeviceKind::Virtual);
        assert_eq!(device_kind(Some(REMOTE_NETWORK_DEVICE), None), DeviceKind::Network);
        assert_eq!(device_kind(None, None), DeviceKind::Other);
    }

    #[test]
    fn app_ids_and_names() {
        let p = proc(r"C:\Program Files\Google\Chrome\Application\chrome.exe", "Google Chrome");
        assert_eq!(app_id(7, Some(&p)), "chrome");
        assert_eq!(app_name(7, Some(&p), None), "Google Chrome");
        let bare = ProcInfo { exe_path: Some(r"C:\x\Game.EXE".into()), ..Default::default() };
        assert_eq!(app_id(7, Some(&bare)), "game");
        assert_eq!(app_name(7, Some(&bare), Some("@%SystemRoot%\\x.dll,-1")), "Game");
        assert_eq!(app_name(7, Some(&bare), Some("My Game")), "My Game");
        assert_eq!(app_id(7, None), "pid-7");
        assert_eq!(app_name(7, None, None), "Process 7");
    }

    #[test]
    fn builds_devices_and_streams() {
        let m = Model::build(&snapshot(), &[]);
        assert_eq!(m.devices.len(), 2);
        let speakers = &m.devices[&DeviceId::from(SPEAKERS)];
        assert!(speakers.is_default);
        assert_eq!(speakers.volume, 50);
        assert_eq!(m.devices[&DeviceId::from(BUDS)].kind, DeviceKind::Bluetooth);
        let s = &m.streams[&StreamId::from("42")];
        assert_eq!(s.app_id.as_str(), "spotify");
        assert_eq!(s.app_name, "Spotify");
        assert_eq!(s.device_ids, vec![DeviceId::from(SPEAKERS)]);
        assert_eq!(s.volume, 100);
    }

    #[test]
    fn active_sessions_win_over_leftover_inactive_ones() {
        let mut a = snapshot();
        a.sessions = vec![session(SPEAKERS, 42, false), session(BUDS, 42, true)];
        let m = Model::build(&a, &[]);
        assert_eq!(m.streams[&StreamId::from("42")].device_ids, vec![DeviceId::from(BUDS)]);

        a.sessions = vec![session(SPEAKERS, 42, false)];
        let m = Model::build(&a, &[]);
        assert_eq!(m.streams[&StreamId::from("42")].device_ids, vec![DeviceId::from(SPEAKERS)]);
    }

    #[test]
    fn a_move_in_progress_reports_the_target() {
        let mut a = snapshot();
        a.sessions = vec![session(SPEAKERS, 42, true), session(BUDS, 42, true)];
        a.moving.insert(42, BUDS.into());
        let m = Model::build(&a, &[]);
        assert_eq!(m.streams[&StreamId::from("42")].device_ids, vec![DeviceId::from(BUDS)]);

        // A move that never finished: the truth, both devices.
        a.moving.clear();
        let m = Model::build(&a, &[]);
        let mut both = vec![DeviceId::from(SPEAKERS), DeviceId::from(BUDS)];
        both.sort();
        assert_eq!(m.streams[&StreamId::from("42")].device_ids, both);
    }

    #[test]
    fn copies_join_the_stream_devices() {
        let mut a = snapshot();
        a.copies.insert(42, vec![BUDS.into()]);
        let m = Model::build(&a, &[]);
        let mut want = vec![DeviceId::from(SPEAKERS), DeviceId::from(BUDS)];
        want.sort();
        assert_eq!(m.streams[&StreamId::from("42")].device_ids, want);
    }

    #[test]
    fn sessions_on_unknown_endpoints_are_ignored() {
        let mut a = snapshot();
        a.sessions = vec![session("{gone}", 42, true)];
        assert!(Model::build(&a, &[]).streams.is_empty());
    }

    #[test]
    fn media_is_matched_by_source() {
        let mut a = snapshot();
        a.sessions.push(session(SPEAKERS, 50, true));
        a.procs.insert(50, ProcInfo {
            exe_path: Some(r"C:\Program Files\Mozilla Firefox\firefox.exe".into()),
            taskbar_id: Some("308046B0AF4A39CB".into()),
            ..Default::default()
        });
        a.sessions.push(session(SPEAKERS, 60, true));
        a.procs.insert(60, ProcInfo {
            exe_path: Some(r"C:\Program Files\WindowsApps\Foo\Foo.exe".into()),
            aumid: Some("Vendor.Foo_abc123!App".into()),
            ..Default::default()
        });
        let media = vec![
            MediaSession { source: "Spotify.exe".into(), media: mock::media("Song", "Artist", true) },
            MediaSession { source: "308046B0AF4A39CB".into(), media: mock::media("Video", "Tube", false) },
            MediaSession { source: "Vendor.Foo_abc123!App".into(), media: mock::media("Pod", "Cast", true) },
            MediaSession { source: "Chrome".into(), media: mock::media("Other", "Tab", true) },
        ];
        let m = Model::build(&a, &media);
        let title = |pid: &str| m.streams[&StreamId::from(pid)].media.as_ref().and_then(|x| x.title.clone());
        assert_eq!(title("42").as_deref(), Some("Song"));
        assert_eq!(title("50").as_deref(), Some("Video"));
        assert_eq!(title("60").as_deref(), Some("Pod"));
        assert_eq!(m.meta[&StreamId::from("42")].media_source.as_deref(), Some("Spotify.exe"));
    }

    #[test]
    fn a_playing_media_session_is_preferred() {
        let media = vec![
            MediaSession { source: "Spotify.exe".into(), media: mock::media("Old", "A", false) },
            MediaSession { source: "Spotify.exe".into(), media: mock::media("Now", "B", true) },
        ];
        let m = Model::build(&snapshot(), &media);
        assert_eq!(m.streams[&StreamId::from("42")].media.as_ref().unwrap().title.as_deref(), Some("Now"));
    }

    #[test]
    fn diff_orders_events() {
        let old = Model::build(&snapshot(), &[]);
        assert!(Model::diff(&old, &Model::build(&snapshot(), &[])).is_empty());

        let mut a = snapshot();
        a.devices.remove(0);
        a.default_device = None;
        let ev = Model::diff(&old, &Model::build(&a, &[]));
        assert_eq!(ev.len(), 2);
        assert!(matches!(&ev[0], BackendEvent::StreamRemoved(s) if s.as_str() == "42"));
        assert!(matches!(&ev[1], BackendEvent::DeviceRemoved(d) if d.as_str() == SPEAKERS));
    }

    #[test]
    fn levels() {
        assert_eq!(level_from_scalar(0.505), 51);
        assert_eq!(level_from_scalar(f32::NAN), 0);
        assert_eq!(level_from_scalar(1.5), 100);
        assert_eq!(scalar_from_level(200), 1.0);
    }
}
