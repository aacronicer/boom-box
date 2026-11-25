// SPDX-License-Identifier: Apache-2.0
//! One app on several devices at once.
//!
//! Windows gives each app a single output, so the app keeps playing natively
//! on one device of the group (the *primary*, set through the audio policy)
//! and Boom Box adds the others: it captures the app ([`ProcessCapture`]) and
//! renders a copy on each other device.
//!
//! The capture is taken after the app's own volume, so the original can't be
//! silenced and replayed; instead the primary is the device with the most
//! latency (Bluetooth, network) and every copy is held back to match it. Each
//! captured packet carries the time the audio engine mixed it; a copy plays a
//! frame at `capture time + offset`, where `offset` is the primary's latency
//! minus the copy's. Each copy's clock is read every cycle and the copy drops
//! or repeats single frames to stay on time, which also absorbs the slow drift
//! between devices' clocks (measured up to ~5 ppm, ≈17 ms an hour, on HDMI).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tracing::{debug, info, warn};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    IAudioClient, IAudioClock, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::HSTRING;

use crate::loopback::{self, CHANNELS, ProcessCapture, RATE};

/// 100 ns ticks per second (QPC positions from WASAPI use this unit).
const TICKS: f64 = 10_000_000.0;
const CH: usize = CHANNELS as usize;
const CYCLE: Duration = Duration::from_millis(5);
/// Render buffer per copy; it only has to cover a few cycles.
const RENDER_BUFFER_100NS: i64 = 60 * 10_000;
/// Within this, a copy counts as on time.
const TOLERANCE_FRAMES: f64 = RATE as f64 * 0.002;
/// Beyond this, jump (silence or skip) instead of nudging one frame a cycle.
const JUMP_FRAMES: f64 = RATE as f64 * 0.020;
/// Never hold more than this per copy (the largest offset plus slack).
const MAX_QUEUE_FRAMES: usize = RATE as usize * 3;

/// Rough output latency by device kind, for picking the primary and the
/// copies' offsets (Windows reports none in shared mode).
pub fn estimated_latency_ms(kind: boombox_core::model::DeviceKind) -> u32 {
    use boombox_core::model::DeviceKind::*;
    match kind {
        Network => 1000,
        Bluetooth => 180,
        Hdmi => 30,
        Wired | Usb | Virtual | Other => 10,
    }
}

/// One copy's queue of captured audio and the decision what to write next.
/// Pure: times are passed in, so it is tested without audio hardware.
#[derive(Debug, Default)]
pub struct CopyQueue {
    /// Interleaved stereo.
    buf: VecDeque<f32>,
    /// When the engine mixed the frame at the front (100 ns ticks).
    head_time: Option<f64>,
}

impl CopyQueue {
    pub fn frames(&self) -> usize {
        self.buf.len() / CH
    }

    /// Appends a captured packet. Packets arrive back to back (silence comes
    /// as silent packets), so only the first one's time is needed.
    pub fn push(&mut self, samples: &[f32], time: u64) {
        if self.buf.is_empty() {
            self.head_time = Some(time as f64);
        }
        self.buf.extend(samples);
        let excess = self.frames().saturating_sub(MAX_QUEUE_FRAMES);
        if excess > 0 {
            self.drop_front(excess);
        }
    }

    fn drop_front(&mut self, frames: usize) {
        let frames = frames.min(self.frames());
        self.buf.drain(..frames * CH);
        if let Some(t) = &mut self.head_time {
            *t += frames as f64 * TICKS / f64::from(RATE);
        }
        if self.buf.is_empty() {
            self.head_time = None;
        }
    }

    /// Fills `out` with up to `free` frames for the copy's render buffer.
    /// `play_next`: when the next frame written will play (100 ns ticks);
    /// `offset`: how long after its capture time a frame must play.
    pub fn next(&mut self, play_next: f64, offset: f64, free: usize, out: &mut Vec<f32>) {
        out.clear();
        let Some(head) = self.head_time else { return };
        let mut free = free;
        // > 0: the copy is late; < 0: early.
        let err = (play_next - (head + offset)) * f64::from(RATE) / TICKS;
        if err < -JUMP_FRAMES {
            // Not due yet: pad with silence up to the moment it is.
            let n = ((-err) as usize).min(free);
            out.resize(n * CH, 0.0);
            free -= n;
        } else if err < -TOLERANCE_FRAMES && free > 0 && self.frames() > 0 {
            // Slightly early: repeat one frame.
            let first: Vec<f32> = self.buf.iter().take(CH).copied().collect();
            out.extend(first);
            free -= 1;
        } else if err > JUMP_FRAMES {
            self.drop_front(err as usize);
        } else if err > TOLERANCE_FRAMES {
            self.drop_front(1);
        }
        let n = free.min(self.frames());
        out.extend(self.buf.drain(..n * CH));
        if let Some(t) = &mut self.head_time {
            *t += n as f64 * TICKS / f64::from(RATE);
        }
        if self.buf.is_empty() {
            self.head_time = None;
        }
    }
}

fn now_ticks(freq: i64) -> f64 {
    let mut c = 0i64;
    // SAFETY: plain counter read.
    let _ = unsafe { QueryPerformanceCounter(&mut c) };
    c as f64 * TICKS / freq as f64
}

/// One device playing a copy.
struct CopyOut {
    endpoint: String,
    offset: f64,
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    clock_freq: u64,
    size: u32,
    written: u64,
    queue: CopyQueue,
}

impl CopyOut {
    fn open(enumerator: &IMMDeviceEnumerator, endpoint: &str, offset_ms: u32) -> windows::core::Result<Self> {
        // SAFETY: plain WASAPI setup on this thread.
        unsafe {
            let device = enumerator.GetDevice(&HSTRING::from(endpoint))?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = loopback::float_format(RATE, CHANNELS);
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                RENDER_BUFFER_100NS,
                0,
                &format,
                None,
            )?;
            let clock: IAudioClock = client.GetService()?;
            let clock_freq = clock.GetFrequency()?;
            Ok(Self {
                endpoint: endpoint.to_owned(),
                offset: f64::from(offset_ms) * 10_000.0,
                size: client.GetBufferSize()?,
                render: client.GetService()?,
                client,
                clock,
                clock_freq,
                written: 0,
                queue: CopyQueue::default(),
            })
        }
    }

    /// When the next frame written plays: from the device clock while it
    /// runs (precise), else from the buffer fill.
    fn play_next(&self, qpc_freq: i64, padding: u32) -> f64 {
        let (mut pos, mut at) = (0u64, 0u64);
        // SAFETY: reading our own stream's clock.
        let ok = unsafe { self.clock.GetPosition(&mut pos, Some(&mut at)) }.is_ok();
        if ok && pos > 0 && at > 0 {
            let played = pos as f64 * f64::from(RATE) / self.clock_freq as f64;
            at as f64 + (self.written as f64 - played) * TICKS / f64::from(RATE)
        } else {
            now_ticks(qpc_freq) + f64::from(padding) * TICKS / f64::from(RATE)
        }
    }

    fn pump(&mut self, qpc_freq: i64, scratch: &mut Vec<f32>) -> windows::core::Result<()> {
        // SAFETY: the buffer from GetBuffer holds `n` frames until ReleaseBuffer.
        unsafe {
            let padding = self.client.GetCurrentPadding()?;
            let free = (self.size - padding) as usize;
            if free == 0 {
                return Ok(());
            }
            let play_next = self.play_next(qpc_freq, padding);
            self.queue.next(play_next, self.offset, free, scratch);
            let n = scratch.len() / CH;
            if n == 0 {
                return Ok(());
            }
            let p = self.render.GetBuffer(n as u32)? as *mut f32;
            std::ptr::copy_nonoverlapping(scratch.as_ptr(), p, scratch.len());
            self.render.ReleaseBuffer(n as u32, 0)?;
            self.written += n as u64;
            if self.written == n as u64 {
                self.client.Start()?;
            }
        }
        Ok(())
    }
}

impl Drop for CopyOut {
    fn drop(&mut self) {
        // SAFETY: stopping our own stream.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// A running group: the capture and its copies, on their own thread.
pub struct Group {
    /// Copies requested, with their offsets (ms).
    pub copies: Vec<(String, u32)>,
    stop: Arc<AtomicBool>,
    live: Arc<Mutex<Vec<String>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Group {
    /// Starts capturing `pid` and playing it on `copies` (endpoint, offset ms).
    /// `changed` is called when the set of live copies changes.
    pub fn start(pid: u32, copies: Vec<(String, u32)>, changed: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let live = Arc::new(Mutex::new(Vec::new()));
        let thread = {
            let (stop, live, copies) = (stop.clone(), live.clone(), copies.clone());
            std::thread::Builder::new()
                .name(format!("boombox-group-{pid}"))
                .spawn(move || run(pid, &copies, &stop, &live, &changed))?
        };
        Ok(Self { copies, stop, live, thread: Some(thread) })
    }

    /// Endpoints currently playing a copy.
    pub fn live(&self) -> Vec<String> {
        self.live.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn set_live(live: &Mutex<Vec<String>>, outs: &[CopyOut], changed: &dyn Fn()) {
    let now: Vec<String> = outs.iter().map(|o| o.endpoint.clone()).collect();
    let mut l = live.lock().unwrap_or_else(|e| e.into_inner());
    if *l != now {
        *l = now;
        drop(l);
        changed();
    }
}

fn run(pid: u32, copies: &[(String, u32)], stop: &AtomicBool, live: &Mutex<Vec<String>>, changed: &dyn Fn()) {
    // SAFETY: COM init for this thread, undone at the end.
    if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
        warn!(pid, "multi-device: COM: {e}");
        return;
    }
    run_inner(pid, copies, stop, live, changed);
    set_live(live, &[], changed);
    // SAFETY: every COM object of this thread has been dropped.
    unsafe { CoUninitialize() };
}

fn run_inner(pid: u32, copies: &[(String, u32)], stop: &AtomicBool, live: &Mutex<Vec<String>>, changed: &dyn Fn()) {
    let mut qpc_freq = 0i64;
    // SAFETY: plain counter read.
    let _ = unsafe { QueryPerformanceFrequency(&mut qpc_freq) };
    // SAFETY: COM is initialised on this thread.
    let enumerator: IMMDeviceEnumerator = match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
        Ok(e) => e,
        Err(e) => return warn!(pid, "multi-device: {e}"),
    };
    let mut capture = match ProcessCapture::start(pid) {
        Ok(c) => c,
        Err(e) => return warn!(pid, "multi-device: cannot capture the app: {e}"),
    };
    let mut outs: Vec<CopyOut> = copies
        .iter()
        .filter_map(|(id, offset)| {
            CopyOut::open(&enumerator, id, *offset)
                .map_err(|e| warn!(pid, endpoint = %id, "multi-device: cannot open output: {e}"))
                .ok()
        })
        .collect();
    info!(pid, copies = outs.len(), "multi-device group started");
    set_live(live, &outs, changed);

    let mut scratch = Vec::new();
    while !stop.load(Ordering::Relaxed) && !outs.is_empty() {
        let read = capture.read_packets(|samples, time| {
            for o in &mut outs {
                o.queue.push(samples, time);
            }
        });
        if let Err(e) = read {
            warn!(pid, "multi-device: capture ended: {e}");
            break;
        }
        let before = outs.len();
        outs.retain_mut(|o| match o.pump(qpc_freq, &mut scratch) {
            Ok(()) => true,
            Err(e) => {
                // Unplugged (AUDCLNT_E_DEVICE_INVALIDATED) or similar.
                debug!(pid, endpoint = %o.endpoint, "multi-device: copy stopped: {e}");
                false
            }
        });
        if outs.len() != before {
            set_live(live, &outs, changed);
        }
        std::thread::sleep(CYCLE);
    }
    info!(pid, "multi-device group stopped");
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: f64 = 10_000.0;

    fn packet(frames: usize, v: f32) -> Vec<f32> {
        vec![v; frames * CH]
    }

    #[test]
    fn waits_with_silence_until_the_offset() {
        let mut q = CopyQueue::default();
        q.push(&packet(480, 0.5), 1_000 * 10_000);
        let mut out = Vec::new();
        // Capture at t=1000 ms, offset 170 ms: due at 1170; next write plays at 1100.
        q.next(1_100.0 * MS, 170.0 * MS, 10_000, &mut out);
        let silent = out.iter().take_while(|s| **s == 0.0).count() / CH;
        assert_eq!(silent, 70 * 48, "70 ms of silence first");
        assert_eq!(out.len() / CH, 70 * 48 + 480, "then the audio");
        assert_eq!(q.frames(), 0);
    }

    #[test]
    fn skips_ahead_when_late() {
        let mut q = CopyQueue::default();
        q.push(&packet(4_800, 0.5), 0);
        let mut out = Vec::new();
        // 50 ms late: drop 50 ms, play the rest.
        q.next(50.0 * MS, 0.0, 100_000, &mut out);
        assert_eq!(out.len() / CH, 4_800 - 2_400);
    }

    #[test]
    fn nudges_one_frame_for_small_errors() {
        let mut q = CopyQueue::default();
        q.push(&packet(1_000, 0.5), 0);
        let mut out = Vec::new();
        q.next(5.0 * MS, 0.0, 100, &mut out); // 5 ms late
        assert_eq!(out.len() / CH, 100);
        assert_eq!(q.frames(), 1_000 - 1 - 100, "one frame dropped");

        let mut q = CopyQueue::default();
        q.push(&packet(1_000, 0.5), 0);
        q.next(-5.0 * MS, 0.0, 100, &mut out); // 5 ms early
        assert_eq!(out.len() / CH, 100);
        assert_eq!(q.frames(), 1_000 - 99, "one frame repeated");
    }

    #[test]
    fn on_time_plays_straight_through_and_tracks_the_head() {
        let mut q = CopyQueue::default();
        q.push(&packet(960, 0.5), 0);
        let mut out = Vec::new();
        q.next(0.0, 0.0, 480, &mut out);
        assert_eq!(out.len() / CH, 480);
        // The head is now 10 ms in; writing at 10 ms is on time.
        q.next(10.0 * MS, 0.0, 480, &mut out);
        assert_eq!(out.len() / CH, 480);
        assert_eq!(q.frames(), 0);
        q.next(20.0 * MS, 0.0, 480, &mut out);
        assert!(out.is_empty(), "nothing captured, nothing written");
    }

    #[test]
    fn queue_is_bounded() {
        let mut q = CopyQueue::default();
        for i in 0..40 {
            q.push(&packet(4_800, 0.1), i * 100 * 10_000);
        }
        assert_eq!(q.frames(), MAX_QUEUE_FRAMES);
    }

    #[test]
    fn slowest_device_kind_is_bluetooth_or_network() {
        use boombox_core::model::DeviceKind::*;
        assert!(estimated_latency_ms(Bluetooth) > estimated_latency_ms(Hdmi));
        assert!(estimated_latency_ms(Hdmi) > estimated_latency_ms(Wired));
        assert!(estimated_latency_ms(Network) > estimated_latency_ms(Bluetooth));
    }
}
