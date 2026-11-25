// SPDX-License-Identifier: Apache-2.0
//! A silent test stream: plays nothing but zeros, so routing can be tested on
//! a dev machine without moving or changing anything the user hears.
//!
//! Like a browser, it plays on whatever Windows says its default output is and
//! reopens when that changes, which is how per-app output (the audio policy)
//! reaches most apps.
//!
//! `cargo run -p boombox-backend-win --example silent_stream -- 60` (seconds)

#[cfg(windows)]
#[allow(unsafe_code)]
fn main() -> windows::core::Result<()> {
    use std::time::{Duration, Instant};

    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, IAudioClient, IAudioRenderClient,
        IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};

    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(60);
    let end = Instant::now() + Duration::from_secs(secs);
    println!("pid {}", std::process::id());

    // SAFETY: plain WASAPI usage on this thread.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        while Instant::now() < end {
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let id = device.GetId()?.to_string()?;
            println!("playing silence on {id}");
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 2_000_000, 0, format, None)?;
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;
            loop {
                let padding = client.GetCurrentPadding()?;
                let free = size - padding;
                if free > 0 {
                    render.GetBuffer(free)?;
                    render.ReleaseBuffer(free, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
                }
                std::thread::sleep(Duration::from_millis(50));
                if Instant::now() >= end {
                    break;
                }
                let now = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?.GetId()?.to_string()?;
                if now != id {
                    break;
                }
            }
            client.Stop()?;
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {}
