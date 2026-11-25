// SPDX-License-Identifier: Apache-2.0
//! Level meters for the VU needles.
//!
//! While a client watches levels, every sink an app plays to (a group sink
//! counts as one) gets a small capture stream on its monitor. Each one reduces
//! the audio to RMS per ~50 ms window, per side; the loudest sink wins. The
//! captures are *passive*, so they never keep an idle speaker awake, and they
//! are marked internal so they never show up as apps.
//!
//! Everything here runs on the PipeWire thread (no `RT_PROCESS`), so plain
//! `Rc<RefCell<…>>` is enough.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};

use boombox_core::model::Levels;
use pipewire as pw;
use pw::properties::properties;
use pw::spa;
use pw::stream::{StreamFlags, StreamListener, StreamRc};
use spa::param::audio::{AudioFormat, AudioInfoRaw};
use spa::param::format::{MediaSubtype, MediaType};
use spa::param::format_utils;
use spa::pod::Pod;
use tokio::sync::watch;
use tracing::{debug, warn};

use crate::graph::INTERNAL_PROP;

/// Length of one RMS window.
const WINDOW: Duration = Duration::from_millis(50);
/// A sink that sent nothing for this long no longer counts (it went quiet or idle).
const STALE: Duration = Duration::from_millis(250);

/// Running sums for one RMS window.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Window {
    sum: [f64; 2],
    frames: u32,
}

impl Window {
    /// Adds interleaved little-endian f32 frames. Mono counts for both sides;
    /// beyond two channels only front left/right are used. Returns the RMS of
    /// both sides each time `frames_per_window` frames are complete.
    pub fn add(&mut self, bytes: &[u8], channels: usize, frames_per_window: u32, mut done: impl FnMut(f32, f32)) {
        let channels = channels.max(1);
        let sample = |frame: &[u8], i: usize| f32::from_le_bytes([frame[i * 4], frame[i * 4 + 1], frame[i * 4 + 2], frame[i * 4 + 3]]);
        for frame in bytes.chunks_exact(4 * channels) {
            let l = sample(frame, 0);
            let r = if channels > 1 { sample(frame, 1) } else { l };
            self.sum[0] += f64::from(l * l);
            self.sum[1] += f64::from(r * r);
            self.frames += 1;
            if self.frames >= frames_per_window.max(1) {
                let n = f64::from(self.frames);
                done((self.sum[0] / n).sqrt() as f32, (self.sum[1] / n).sqrt() as f32);
                *self = Window::default();
            }
        }
    }
}

/// The latest window of every metered sink, combined into one [`Levels`].
pub struct Mix {
    latest: HashMap<String, (f32, f32, Instant)>,
    tx: watch::Sender<Levels>,
}

impl Mix {
    fn update(&mut self, sink: &str, left: f32, right: f32) {
        self.latest.insert(sink.to_owned(), (left, right, Instant::now()));
        self.emit();
    }

    fn forget(&mut self, sink: &str) {
        if self.latest.remove(sink).is_some() {
            self.emit();
        }
    }

    fn emit(&mut self) {
        let now = Instant::now();
        self.latest.retain(|_, (_, _, at)| now.duration_since(*at) < STALE);
        let (l, r) = self.latest.values().fold((0f32, 0f32), |(a, b), (l, r, _)| (a.max(*l), b.max(*r)));
        let next = Levels::from_rms(l, r);
        self.tx.send_if_modified(|cur| std::mem::replace(cur, next) != next);
    }
}

struct Capture {
    sink: String,
    channels: usize,
    rate: u32,
    window: Window,
    mix: Rc<RefCell<Mix>>,
}

struct Meter {
    _listener: StreamListener<Capture>,
    stream: StreamRc,
}

impl Drop for Meter {
    fn drop(&mut self) {
        let _ = self.stream.disconnect();
    }
}

/// All meters of the PipeWire thread.
pub struct Meters {
    on: bool,
    mix: Rc<RefCell<Mix>>,
    meters: HashMap<String, Meter>,
}

impl Meters {
    pub fn new(tx: watch::Sender<Levels>) -> Self {
        Self { on: false, mix: Rc::new(RefCell::new(Mix { latest: HashMap::new(), tx })), meters: HashMap::new() }
    }

    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    /// Whether [`sync`](Self::sync) would change anything for these busy sinks.
    pub fn needs_sync(&self, busy: &BTreeSet<String>) -> bool {
        let wanted = if self.on { busy.len() } else { 0 };
        wanted != self.meters.len() || (self.on && busy.iter().any(|s| !self.meters.contains_key(s)))
    }

    /// Meters exactly the busy sinks while on, nothing while off.
    pub fn sync(&mut self, core: &pw::core::CoreRc, busy: &BTreeSet<String>) {
        let gone: Vec<String> =
            self.meters.keys().filter(|s| !self.on || !busy.contains(*s)).cloned().collect();
        for sink in gone {
            self.meters.remove(&sink);
            self.mix.borrow_mut().forget(&sink);
            debug!(%sink, "level meter closed");
        }
        if !self.on {
            return;
        }
        for sink in busy {
            if self.meters.contains_key(sink) {
                continue;
            }
            match open(core, sink, self.mix.clone()) {
                Ok(meter) => {
                    debug!(%sink, "level meter opened");
                    self.meters.insert(sink.clone(), meter);
                }
                Err(e) => warn!(%sink, "cannot meter output: {e}"),
            }
        }
    }
}

/// `EnumFormat` asking for 32-bit float at the graph's own rate and channels.
fn f32_format() -> Option<Vec<u8>> {
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    let obj = spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &spa::pod::Value::Object(obj))
        .ok()
        .map(|(cursor, _)| cursor.into_inner())
}

fn open(core: &pw::core::CoreRc, sink: &str, mix: Rc<RefCell<Mix>>) -> Result<Meter, pw::Error> {
    let props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::MEDIA_ROLE => "Music",
        "target.object" => sink,
        // Capture the sink's monitor, not a microphone.
        "stream.capture.sink" => "true",
        // Never keep the sink running, never follow it elsewhere.
        "node.passive" => "true",
        "node.dont-reconnect" => "true",
        "node.name" => "boombox.meter",
        "node.description" => "Boom Box level meter",
        "node.latency" => "1024/48000",
        INTERNAL_PROP => "true",
    };
    let stream = StreamRc::new(core.clone(), "boombox-meter", props)?;
    let capture = Capture { sink: sink.to_owned(), channels: 2, rate: 48_000, window: Window::default(), mix };
    let listener = stream
        .add_local_listener_with_user_data(capture)
        .param_changed(|_, cap, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            if !matches!(format_utils::parse_format(param), Ok((MediaType::Audio, MediaSubtype::Raw))) {
                return;
            }
            let mut info = AudioInfoRaw::default();
            if info.parse(param).is_ok() {
                cap.channels = (info.channels() as usize).max(1);
                cap.rate = info.rate().max(1);
                cap.window = Window::default();
            }
        })
        .process(|stream, cap| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let (offset, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
            let Some(bytes) = data.data() else { return };
            let end = offset.saturating_add(size).min(bytes.len());
            let frames_per_window = (cap.rate as u64 * WINDOW.as_millis() as u64 / 1000) as u32;
            let Capture { sink, channels, window, mix, .. } = cap;
            window.add(&bytes[offset.min(end)..end], *channels, frames_per_window, |l, r| {
                mix.borrow_mut().update(sink, l, r);
            });
        })
        .register()?;

    let format = f32_format().ok_or(pw::Error::CreationFailed)?;
    let pod = Pod::from_bytes(&format).ok_or(pw::Error::CreationFailed)?;
    stream.connect(
        spa::utils::Direction::Input,
        None,
        StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
        &mut [pod],
    )?;
    Ok(Meter { _listener: listener, stream })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(samples: &[f32]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    #[test]
    fn rms_per_window_and_side() {
        let mut w = Window::default();
        let mut out = vec![];
        // Stereo: left full-scale square wave, right silent; 4 frames per window.
        let bytes = frames(&[1.0, 0.0, -1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.5, 0.0]);
        w.add(&bytes, 2, 4, |l, r| out.push((l, r)));
        assert_eq!(out, vec![(1.0, 0.0)]);
        assert_eq!(w.frames, 1, "the fifth frame starts the next window");
    }

    #[test]
    fn mono_counts_for_both_sides_and_extra_channels_are_ignored() {
        let mut out = vec![];
        Window::default().add(&frames(&[0.5, 0.5]), 1, 2, |l, r| out.push((l, r)));
        assert_eq!(out, vec![(0.5, 0.5)]);
        out.clear();
        // 5.1: only FL/FR count.
        Window::default().add(&frames(&[0.5, 0.25, 1.0, 1.0, 1.0, 1.0]), 6, 1, |l, r| out.push((l, r)));
        assert_eq!(out, vec![(0.5, 0.25)]);
    }

    #[test]
    fn the_loudest_sink_wins_and_forgotten_sinks_drop_out() {
        let (tx, rx) = watch::channel(Levels::SILENT);
        let mut mix = Mix { latest: HashMap::new(), tx };
        mix.update("speakers", 0.1, 0.1);
        mix.update("boult", 0.5, 0.05);
        assert_eq!(*rx.borrow(), Levels::from_rms(0.5, 0.1));
        mix.forget("boult");
        assert_eq!(*rx.borrow(), Levels::from_rms(0.1, 0.1));
        mix.forget("speakers");
        assert_eq!(*rx.borrow(), Levels::SILENT);
    }
}
