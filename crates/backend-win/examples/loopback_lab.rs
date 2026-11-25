// SPDX-License-Identifier: Apache-2.0
//! Experiments for multi-device playback on Windows.
//!
//! - `tone <output name> <secs> [dBFS]`: a 440 Hz tone on one output, -80 dBFS
//!   by default: inaudible, but the capture can still measure it.
//! - `capture <pid> <secs>`: process loopback capture of `pid`; prints the level 4x/s.
//! - `clocks <secs> <output name>...`: plays silence on each output and
//!   reports its latency and how fast its clock drifts from the system clock.
//!
//! `cargo run -p boombox-backend-win --example loopback_lab -- tone HDMI 30`

#[cfg(windows)]
#[allow(unsafe_code)]
mod lab {
    use std::time::{Duration, Instant};

    use boombox_backend_win::loopback::{self, ProcessCapture};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
        DEVICE_STATE_ACTIVE, IAudioClient, IAudioClock, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
        MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ};
    use windows::core::GUID;

    const FRIENDLY_NAME: PROPERTYKEY =
        PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

    type R<T> = windows::core::Result<T>;

    fn find(name: &str) -> R<(IMMDevice, String)> {
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let list = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..list.GetCount()? {
                let d = list.Item(i)?;
                let n = d.OpenPropertyStore(STGM_READ)?.GetValue(&FRIENDLY_NAME)?.to_string();
                if n.to_lowercase().contains(&name.to_lowercase()) {
                    return Ok((d, n));
                }
            }
        }
        panic!("no active output matching {name:?}");
    }

    struct Out {
        name: String,
        client: IAudioClient,
        render: IAudioRenderClient,
        size: u32,
    }

    fn open(name: &str) -> R<Out> {
        let (dev, name) = find(name)?;
        unsafe {
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let fmt = loopback::float_format(48_000, 2);
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                1_000_000,
                0,
                &fmt,
                None,
            )?;
            let size = client.GetBufferSize()?;
            let render = client.GetService()?;
            Ok(Out { name, client, render, size })
        }
    }

    /// Fills the free part of the buffer; `fill` writes interleaved stereo.
    fn feed(o: &Out, fill: impl FnOnce(&mut [f32])) -> R<()> {
        unsafe {
            let free = o.size - o.client.GetCurrentPadding()?;
            if free == 0 {
                return Ok(());
            }
            let p = o.render.GetBuffer(free)? as *mut f32;
            fill(std::slice::from_raw_parts_mut(p, free as usize * 2));
            o.render.ReleaseBuffer(free, 0)
        }
    }

    pub fn tone(name: &str, secs: u64, dbfs: f32) -> R<()> {
        let o = open(name)?;
        let amp = 10f32.powf(dbfs / 20.0);
        println!("pid {} tone on {:?} at {dbfs} dBFS", std::process::id(), o.name);
        let mut phase = 0f32;
        let step = 440.0 * std::f32::consts::TAU / 48_000.0;
        unsafe { o.client.Start()? };
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            feed(&o, |buf| {
                for f in buf.chunks_exact_mut(2) {
                    let v = amp * phase.sin();
                    f[0] = v;
                    f[1] = v;
                    phase = (phase + step) % std::f32::consts::TAU;
                }
            })?;
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    pub fn capture(pid: u32, secs: u64) -> R<()> {
        let mut cap = ProcessCapture::start(pid)?;
        println!("capturing pid {pid}");
        let end = Instant::now() + Duration::from_secs(secs);
        let mut buf = Vec::new();
        let mut tick = Instant::now();
        while Instant::now() < end {
            cap.read(&mut buf)?;
            if tick.elapsed() >= Duration::from_millis(250) {
                let rms = (buf.iter().map(|s| s * s).sum::<f32>() / buf.len().max(1) as f32).sqrt();
                let db = if rms > 0.0 { 20.0 * rms.log10() } else { f32::NEG_INFINITY };
                println!("frames {:6}  rms {db:6.1} dBFS", buf.len() / 2);
                buf.clear();
                tick = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    pub fn clocks(secs: u64, names: &[String]) -> R<()> {
        let outs: Vec<Out> = names.iter().map(|n| open(n)).collect::<R<_>>()?;
        let clocks: Vec<(IAudioClock, u64)> = outs
            .iter()
            .map(|o| unsafe {
                let c: IAudioClock = o.client.GetService()?;
                let f = c.GetFrequency()?;
                Ok((c, f))
            })
            .collect::<R<_>>()?;
        for o in &outs {
            unsafe {
                feed(o, |b| b.fill(0.0))?;
                o.client.Start()?;
                println!(
                    "{:?}: stream latency {:.1} ms, buffer {:.1} ms",
                    o.name,
                    o.client.GetStreamLatency()? as f64 / 1e4,
                    f64::from(o.size) / 48.0
                );
            }
        }
        let read = |c: &IAudioClock, f: u64| -> R<(f64, f64)> {
            let (mut pos, mut qpc) = (0u64, 0u64);
            unsafe { c.GetPosition(&mut pos, Some(&mut qpc))? };
            Ok((pos as f64 / f as f64, qpc as f64 / 1e7))
        };
        let warmup = Instant::now() + Duration::from_secs(2);
        while Instant::now() < warmup {
            for o in &outs {
                feed(o, |b| b.fill(0.0))?;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let start: Vec<(f64, f64)> = clocks.iter().map(|(c, f)| read(c, *f)).collect::<R<_>>()?;
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            for o in &outs {
                feed(o, |b| b.fill(0.0))?;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        for (i, (c, f)) in clocks.iter().enumerate() {
            let (dev, sys) = read(c, *f)?;
            let (dev0, sys0) = start[i];
            let ppm = ((dev - dev0) / (sys - sys0) - 1.0) * 1e6;
            println!(
                "{:?}: drift {ppm:+.1} ppm over {:.0} s (= {:+.2} ms per minute)",
                outs[i].name,
                sys - sys0,
                ppm * 60.0 / 1000.0
            );
        }
        Ok(())
    }

    pub fn main() -> R<()> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let args: Vec<String> = std::env::args().skip(1).collect();
        match args.first().map(String::as_str) {
            Some("tone") => tone(&args[1], args[2].parse().unwrap(), args.get(3).map_or(-80.0, |a| a.parse().unwrap())),
            Some("capture") => capture(args[1].parse().unwrap(), args[2].parse().unwrap()),
            Some("clocks") => clocks(args[1].parse().unwrap(), &args[2..]),
            _ => {
                eprintln!("usage: tone <output> <secs> [dBFS] | capture <pid> <secs> | clocks <secs> <output>...");
                Ok(())
            }
        }
    }
}

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    lab::main()
}

#[cfg(not(windows))]
fn main() {}
