// SPDX-License-Identifier: Apache-2.0
//! The VU meters: each output's peak meter (`IAudioMeterInformation`), read
//! about 20 times a second while someone watches. Reading a meter never
//! touches the audio itself, and no capture is needed.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use boombox_core::model::Levels;
use tokio::sync::watch;
use tracing::warn;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{DEVICE_STATE_ACTIVE, IMMDeviceEnumerator, MMDeviceEnumerator, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};

const TICK: Duration = Duration::from_millis(50);
/// Pick up outputs that come and go.
const REFRESH: Duration = Duration::from_secs(2);

pub enum Msg {
    Metering(bool),
    Quit,
}

pub type Sender = mpsc::Sender<Msg>;

/// A peak meter swings higher than the ~50 ms RMS the [`Levels`] scale is
/// defined on; a sine's RMS is its peak / √2, music sits lower still.
fn level_from_peak(peak: f32) -> u8 {
    boombox_core::model::level_from_rms(peak * std::f32::consts::FRAC_1_SQRT_2)
}

pub fn spawn(levels: watch::Sender<Levels>) -> std::io::Result<Sender> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().name("boombox-meter".into()).spawn(move || {
        // SAFETY: COM init for this thread, undone at the end.
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            warn!("no VU meters: COM: {e}");
            return;
        }
        // SAFETY: COM is initialised on this thread.
        match unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
            Ok(enumerator) => run(&enumerator, &rx, &levels),
            Err(e) => warn!("no VU meters: {e}"),
        }
        // SAFETY: every COM object of this thread has been dropped.
        unsafe { CoUninitialize() };
    })?;
    Ok(tx)
}

fn meters(enumerator: &IMMDeviceEnumerator) -> Vec<IAudioMeterInformation> {
    let mut out = Vec::new();
    // SAFETY: plain WASAPI queries.
    unsafe {
        let Ok(list) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return out };
        for i in 0..list.GetCount().unwrap_or(0) {
            if let Ok(m) = list.Item(i).and_then(|d| d.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)) {
                out.push(m);
            }
        }
    }
    out
}

/// Loudest left/right peak over every output.
fn read(meters: &[IAudioMeterInformation]) -> Levels {
    let (mut left, mut right) = (0f32, 0f32);
    let mut buf = [0f32; 8];
    for m in meters {
        // SAFETY: `buf` holds `n` floats.
        unsafe {
            let n = m.GetMeteringChannelCount().unwrap_or(0).min(buf.len() as u32);
            if n == 0 || m.GetChannelsPeakValues(&mut buf[..n as usize]).is_err() {
                continue;
            }
            left = left.max(buf[0]);
            right = right.max(if n > 1 { buf[1] } else { buf[0] });
        }
    }
    Levels { left: level_from_peak(left), right: level_from_peak(right) }
}

fn run(enumerator: &IMMDeviceEnumerator, rx: &mpsc::Receiver<Msg>, levels: &watch::Sender<Levels>) {
    let mut on = false;
    let mut list = Vec::new();
    let mut refreshed = Instant::now();
    loop {
        let msg = if on {
            match rx.recv_timeout(TICK) {
                Ok(m) => Some(m),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            }
        };
        match msg {
            Some(Msg::Metering(want)) => {
                if want && !on {
                    list = meters(enumerator);
                    refreshed = Instant::now();
                }
                if !want {
                    list.clear();
                    levels.send_replace(Levels::SILENT);
                }
                on = want;
                continue;
            }
            Some(Msg::Quit) => return,
            None => {}
        }
        if refreshed.elapsed() >= REFRESH {
            list = meters(enumerator);
            refreshed = Instant::now();
        }
        let now = read(&list);
        levels.send_if_modified(|old| {
            let changed = *old != now;
            *old = now;
            changed
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_map_to_rms_scale() {
        assert_eq!(level_from_peak(0.0), 0);
        assert_eq!(level_from_peak(1.0), 95, "a full-scale sine is −3 dBFS RMS");
    }
}
