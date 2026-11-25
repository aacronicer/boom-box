// SPDX-License-Identifier: Apache-2.0
//! The audio thread: owns every WASAPI object (COM, multithreaded apartment),
//! scans endpoints and sessions into an [`AudioSnapshot`] and runs commands.
//!
//! Windows notifications (device added/removed/default changed, session
//! created) wake the thread for an immediate rescan; otherwise it rescans
//! every [`POLL`], which also picks up volume changes made elsewhere.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tokio::sync::{oneshot, watch};
use tracing::{debug, warn};
use windows::Win32::Foundation::{PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole,
    IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2, IAudioSessionNotification,
    IAudioSessionNotification_Impl, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ,
};
use windows::core::{GUID, Interface, PCWSTR, PWSTR, Ref, implement};

use crate::multi::Group;
use crate::model::{AudioSnapshot, ProcInfo, RawDevice, RawSession, scalar_from_level};
use crate::policy::PolicyConfig;
use crate::procinfo;

/// Rescan interval when nothing notifies us.
const POLL: Duration = Duration::from_millis(500);
/// Notifications come in bursts; wait this long for the rest before rescanning.
const DEBOUNCE: Duration = Duration::from_millis(40);
/// An app should have moved to its new output by then; if not, pin it again
/// (once). A Bluetooth output that just reconnected may not take a stream at
/// first.
const MOVE_TIMEOUT: Duration = Duration::from_millis(1500);

const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};
const PKEY_DEVICE_ENUMERATOR_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 24,
};
const PKEY_AUDIO_ENDPOINT_FORM_FACTOR: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
    pid: 0,
};

pub enum Cmd {
    SetDeviceVolume { id: String, level: u8 },
    SetSessionVolume { pid: u32, level: u8 },
    /// `device`: where the app itself plays (`None`: back to the default
    /// device); `copies`: other devices that get a copy (endpoint, offset ms).
    Route { pid: u32, device: Option<String>, copies: Vec<(String, u32)> },
}

#[derive(Debug, thiserror::Error)]
pub enum CmdError {
    #[error("unknown device")]
    UnknownDevice,
    #[error("unknown stream")]
    UnknownStream,
    #[error("per-app output is not available on this version of Windows")]
    NoPolicy,
    #[error("{0}")]
    Os(#[from] windows::core::Error),
    #[error("cannot start the multi-device thread: {0}")]
    Thread(String),
}

pub enum Msg {
    Wake,
    Cmd(Cmd, oneshot::Sender<Result<(), CmdError>>),
    Quit,
}

pub type Sender = mpsc::Sender<Msg>;

/// Starts the audio thread. `ready` gets the outcome of COM setup and the
/// first scan (published on `snapshots` before `ready` fires).
pub fn spawn(
    snapshots: watch::Sender<AudioSnapshot>,
    ready: oneshot::Sender<Result<(), String>>,
) -> std::io::Result<Sender> {
    let (tx, rx) = mpsc::channel();
    let wake = tx.clone();
    std::thread::Builder::new().name("boombox-wasapi".into()).spawn(move || {
        // SAFETY: COM init for this thread, undone at the end.
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            let _ = ready.send(Err(format!("COM: {e}")));
            return;
        }
        match State::new(wake) {
            Ok(mut state) => {
                snapshots.send_replace(state.scan());
                let _ = ready.send(Ok(()));
                run(&mut state, &rx, &snapshots);
                state.close();
            }
            Err(e) => {
                let _ = ready.send(Err(format!("audio devices: {e}")));
            }
        }
        // SAFETY: every COM object of this thread has been dropped.
        unsafe { CoUninitialize() };
    })?;
    Ok(tx)
}

fn run(state: &mut State, rx: &mpsc::Receiver<Msg>, snapshots: &watch::Sender<AudioSnapshot>) {
    loop {
        match rx.recv_timeout(POLL) {
            Ok(Msg::Wake) => {
                std::thread::sleep(DEBOUNCE);
                // Swallow the rest of the burst, but still run commands.
                while let Ok(msg) = rx.try_recv() {
                    match msg {
                        Msg::Wake => {}
                        Msg::Cmd(cmd, reply) => {
                            let _ = reply.send(state.exec(cmd));
                        }
                        Msg::Quit => return,
                    }
                }
            }
            Ok(Msg::Cmd(cmd, reply)) => {
                let _ = reply.send(state.exec(cmd));
            }
            Ok(Msg::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let snap = state.scan();
        snapshots.send_if_modified(|old| {
            if *old == snap {
                false
            } else {
                *old = snap;
                true
            }
        });
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWake(Sender);

impl DeviceWake {
    fn wake(&self) -> windows::core::Result<()> {
        let _ = self.0.send(Msg::Wake);
        Ok(())
    }
}

impl IMMNotificationClient_Impl for DeviceWake_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> windows::core::Result<()> {
        self.wake()
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        self.wake()
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        self.wake()
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, _role: ERole, _id: &PCWSTR) -> windows::core::Result<()> {
        if flow == eRender { self.wake() } else { Ok(()) }
    }
    fn OnPropertyValueChanged(&self, _id: &PCWSTR, key: &PROPERTYKEY) -> windows::core::Result<()> {
        if *key == PKEY_DEVICE_FRIENDLY_NAME { self.wake() } else { Ok(()) }
    }
}

#[implement(IAudioSessionNotification)]
struct SessionWake(Sender);

impl IAudioSessionNotification_Impl for SessionWake_Impl {
    fn OnSessionCreated(&self, _session: Ref<'_, IAudioSessionControl>) -> windows::core::Result<()> {
        let _ = self.0.send(Msg::Wake);
        Ok(())
    }
}

struct Endpoint {
    device: IMMDevice,
    volume: IAudioEndpointVolume,
    sessions: IAudioSessionManager2,
    notify: IAudioSessionNotification,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // SAFETY: unregistering the callback we registered.
        unsafe {
            let _ = self.sessions.UnregisterSessionNotification(&self.notify);
        }
    }
}

struct State {
    enumerator: IMMDeviceEnumerator,
    device_wake: IMMNotificationClient,
    wake: Sender,
    policy: Option<PolicyConfig>,
    endpoints: HashMap<String, Endpoint>,
    procs: HashMap<u32, ProcInfo>,
    /// Apps playing on several devices: Boom Box's copies.
    groups: HashMap<u32, Group>,
    /// Apps just sent to an output, until they show up there.
    moving: HashMap<u32, Move>,
    own_pid: u32,
}

struct Move {
    /// Where the app should end up (for `unroute`: the default device then).
    device: String,
    /// Pinned there (`route`), or handed back to the default (`unroute`).
    pinned: bool,
    deadline: Instant,
    retried: bool,
}

/// The app plays on `device` and nowhere else.
fn only_on(sessions: &[RawSession], pid: u32, device: &str) -> bool {
    let mut active = sessions.iter().filter(|s| s.pid == pid && s.active).peekable();
    active.peek().is_some() && active.all(|s| s.device_id == device)
}

/// Points the app at `device`. Windows only tells the app when its setting
/// *changes*: after the device dropped out and came back the setting still
/// names it, so setting it again would do nothing. Clear it first then, but
/// only if the app isn't already playing there (a repeat would make it hop to
/// the default device and back).
fn pin(policy: &PolicyConfig, pid: u32, device: Option<&str>, plays_there: bool) -> windows::core::Result<()> {
    if device.is_some() && policy.app_output(pid).ok().flatten().as_deref() == device {
        if plays_there {
            return Ok(());
        }
        policy.set_app_output(pid, None)?;
    }
    policy.set_app_output(pid, device)
}

/// Reads a COM-allocated wide string and frees it.
///
/// # Safety
/// `p` must be null or a string allocated with `CoTaskMemAlloc`.
unsafe fn take_pwstr(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: per the contract above.
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

impl State {
    fn new(wake: Sender) -> windows::core::Result<Self> {
        // SAFETY: COM is initialised on this thread.
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device_wake: IMMNotificationClient = DeviceWake(wake.clone()).into();
            enumerator.RegisterEndpointNotificationCallback(&device_wake)?;
            let policy = match PolicyConfig::new() {
                Ok(p) => Some(p),
                Err(e) => {
                    warn!("per-app output unavailable (IAudioPolicyConfigFactory): {e}");
                    None
                }
            };
            Ok(Self {
                enumerator,
                device_wake,
                wake,
                policy,
                endpoints: HashMap::new(),
                procs: HashMap::new(),
                groups: HashMap::new(),
                moving: HashMap::new(),
                own_pid: std::process::id(),
            })
        }
    }

    fn close(&mut self) {
        self.groups.clear();
        self.endpoints.clear();
        // SAFETY: unregistering the callback we registered.
        unsafe {
            let _ = self.enumerator.UnregisterEndpointNotificationCallback(&self.device_wake);
        }
    }

    fn open_endpoint(&self, device: IMMDevice) -> windows::core::Result<Endpoint> {
        // SAFETY: activating interfaces on a live device.
        unsafe {
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let sessions: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            // Without a registered notification the session enumerator does
            // not pick up sessions created after it (documented quirk).
            let notify: IAudioSessionNotification = SessionWake(self.wake.clone()).into();
            sessions.RegisterSessionNotification(&notify)?;
            Ok(Endpoint { device, volume, sessions, notify })
        }
    }

    fn scan(&mut self) -> AudioSnapshot {
        let mut snap = AudioSnapshot::default();
        // SAFETY: plain WASAPI queries on objects owned by this thread.
        unsafe {
            snap.default_device = self
                .enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ok()
                .and_then(|d| take_pwstr(d.GetId().ok()?));

            let mut seen = HashSet::new();
            if let Ok(list) = self.enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
                for i in 0..list.GetCount().unwrap_or(0) {
                    let Ok(device) = list.Item(i) else { continue };
                    let Some(id) = device.GetId().ok().and_then(|p| take_pwstr(p)) else { continue };
                    if !self.endpoints.contains_key(&id) {
                        match self.open_endpoint(device) {
                            Ok(ep) => {
                                self.endpoints.insert(id.clone(), ep);
                            }
                            Err(e) => {
                                debug!(%id, "cannot open endpoint: {e}");
                                continue;
                            }
                        }
                    }
                    seen.insert(id);
                }
            }
            self.endpoints.retain(|id, _| seen.contains(id));

            let mut pids = HashSet::new();
            for (id, ep) in &self.endpoints {
                snap.devices.push(read_device(id, ep));
                for s in read_sessions(id, ep, self.own_pid) {
                    pids.insert(s.pid);
                    snap.sessions.push(s);
                }
            }
            snap.devices.sort_by(|a, b| a.id.cmp(&b.id));
            snap.sessions.sort_by(|a, b| (a.pid, &a.device_id).cmp(&(b.pid, &b.device_id)));

            self.procs.retain(|pid, _| pids.contains(pid));
            self.check_moves(&snap, &pids);
            for (pid, m) in &self.moving {
                snap.moving.insert(*pid, m.device.clone());
            }
            // A group ends with its app.
            self.groups.retain(|pid, _| pids.contains(pid));
            for (pid, g) in &self.groups {
                let live = g.live();
                if !live.is_empty() {
                    snap.copies.insert(*pid, live);
                }
            }
            for pid in pids {
                let info = self.procs.entry(pid).or_insert_with(|| procinfo::lookup(pid));
                snap.procs.insert(pid, info.clone());
            }
        }
        snap
    }

    /// Follows up on apps just sent to an output: done once they play there,
    /// pinned again once if they haven't moved in time.
    fn check_moves(&mut self, snap: &AudioSnapshot, pids: &HashSet<u32>) {
        let Some(policy) = &self.policy else { return };
        let now = Instant::now();
        self.moving.retain(|pid, m| {
            if !pids.contains(pid) {
                return false;
            }
            let arrived = only_on(&snap.sessions, *pid, &m.device);
            let silent = !snap.sessions.iter().any(|s| s.pid == *pid && s.active);
            if arrived || silent && m.retried {
                return false;
            }
            if now < m.deadline {
                return true;
            }
            if m.retried || !m.pinned {
                warn!(pid, device = %m.device, "the app did not move to its output");
                return false;
            }
            debug!(pid, device = %m.device, "the app has not moved yet; pinning it again");
            // Clear, then set: a real change the app is told about.
            let _ = policy.set_app_output(*pid, None).and_then(|()| policy.set_app_output(*pid, Some(&m.device)));
            m.retried = true;
            m.deadline = now + MOVE_TIMEOUT;
            true
        });
    }

    fn exec(&mut self, cmd: Cmd) -> Result<(), CmdError> {
        // SAFETY: plain WASAPI calls on objects owned by this thread.
        unsafe {
            match cmd {
                Cmd::SetDeviceVolume { id, level } => {
                    let ep = self.endpoints.get(&id).ok_or(CmdError::UnknownDevice)?;
                    ep.volume.SetMasterVolumeLevelScalar(scalar_from_level(level), std::ptr::null())?;
                }
                Cmd::SetSessionVolume { pid, level } => {
                    let mut found = false;
                    for ep in self.endpoints.values() {
                        for (s, _) in sessions_of(ep) {
                            if s.GetProcessId().ok() == Some(pid) {
                                s.cast::<ISimpleAudioVolume>()?
                                    .SetMasterVolume(scalar_from_level(level), std::ptr::null())?;
                                found = true;
                            }
                        }
                    }
                    if !found {
                        return Err(CmdError::UnknownStream);
                    }
                }
                Cmd::Route { pid, device, copies } => {
                    let policy = self.policy.as_ref().ok_or(CmdError::NoPolicy)?;
                    let mut wanted = device.iter().chain(copies.iter().map(|(id, _)| id));
                    if wanted.any(|id| !self.endpoints.contains_key(id)) {
                        return Err(CmdError::UnknownDevice);
                    }
                    if self.groups.get(&pid).is_some_and(|g| g.copies != copies) {
                        self.groups.remove(&pid);
                    }
                    let sessions: Vec<RawSession> =
                        self.endpoints.iter().flat_map(|(id, ep)| read_sessions(id, ep, self.own_pid)).collect();
                    let plays_there = device.as_deref().is_some_and(|d| only_on(&sessions, pid, d));
                    pin(policy, pid, device.as_deref(), plays_there)?;
                    debug!(pid, ?device, plays_there, pinned = ?policy.app_output(pid).ok().flatten(), "app output set");
                    let target = device.clone().or_else(|| {
                        self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok().and_then(|d| take_pwstr(d.GetId().ok()?))
                    });
                    match target {
                        Some(t) if !only_on(&sessions, pid, &t) => {
                            let deadline = Instant::now() + MOVE_TIMEOUT;
                            self.moving.insert(pid, Move { device: t, pinned: device.is_some(), deadline, retried: false });
                        }
                        _ => {
                            self.moving.remove(&pid);
                        }
                    }
                    if !copies.is_empty() && !self.groups.contains_key(&pid) {
                        let wake = self.wake.clone();
                        let group = Group::start(pid, copies, move || {
                            let _ = wake.send(Msg::Wake);
                        })
                        .map_err(|e| CmdError::Thread(e.to_string()))?;
                        self.groups.insert(pid, group);
                    }
                }
            }
        }
        Ok(())
    }
}

/// # Safety
/// Calls into WASAPI; `ep` must belong to the calling thread.
unsafe fn read_device(id: &str, ep: &Endpoint) -> RawDevice {
    // SAFETY: per the contract above.
    unsafe {
        let store = ep.device.OpenPropertyStore(STGM_READ).ok();
        let prop = |key: &PROPERTYKEY| store.as_ref().and_then(|s| s.GetValue(key).ok());
        let name = prop(&PKEY_DEVICE_FRIENDLY_NAME).map(|v| v.to_string()).filter(|s| !s.is_empty());
        let enumerator = prop(&PKEY_DEVICE_ENUMERATOR_NAME).map(|v| v.to_string()).filter(|s| !s.is_empty());
        let form_factor = prop(&PKEY_AUDIO_ENDPOINT_FORM_FACTOR).and_then(|v| u32::try_from(&v).ok());
        RawDevice {
            id: id.to_owned(),
            name: name.unwrap_or_else(|| "Unknown output".to_owned()),
            form_factor,
            enumerator,
            volume: ep.volume.GetMasterVolumeLevelScalar().unwrap_or(0.0),
            muted: ep.volume.GetMute().map(|b| b.as_bool()).unwrap_or(false),
        }
    }
}

/// Live (non-expired) sessions of an endpoint, with their active flag.
///
/// # Safety
/// Calls into WASAPI; `ep` must belong to the calling thread.
unsafe fn sessions_of(ep: &Endpoint) -> Vec<(IAudioSessionControl2, bool)> {
    let mut out = Vec::new();
    // SAFETY: per the contract above.
    unsafe {
        let Ok(list) = ep.sessions.GetSessionEnumerator() else { return out };
        for i in 0..list.GetCount().unwrap_or(0) {
            let Ok(ctl) = list.GetSession(i) else { continue };
            let Ok(state) = ctl.GetState() else { continue };
            if state == AudioSessionStateExpired {
                continue;
            }
            let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
            if ctl2.IsSystemSoundsSession() == S_OK {
                continue;
            }
            out.push((ctl2, state == AudioSessionStateActive));
        }
    }
    out
}

/// # Safety
/// Calls into WASAPI; `ep` must belong to the calling thread.
unsafe fn read_sessions(device_id: &str, ep: &Endpoint, own_pid: u32) -> Vec<RawSession> {
    let mut out = Vec::new();
    // SAFETY: per the contract above.
    unsafe {
        for (ctl, active) in sessions_of(ep) {
            let Ok(pid) = ctl.GetProcessId() else { continue };
            if pid == 0 || pid == own_pid {
                continue;
            }
            let vol = ctl.cast::<ISimpleAudioVolume>().ok();
            out.push(RawSession {
                device_id: device_id.to_owned(),
                pid,
                active,
                display_name: ctl.GetDisplayName().ok().and_then(|p| take_pwstr(p)),
                volume: vol.as_ref().and_then(|v| v.GetMasterVolume().ok()).unwrap_or(1.0),
                muted: vol.as_ref().and_then(|v| v.GetMute().ok()).is_some_and(|b| b.as_bool()),
            });
        }
    }
    out
}
