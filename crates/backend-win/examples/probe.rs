// SPDX-License-Identifier: Apache-2.0
//! Read-only: prints the devices, streams, media sessions and levels the
//! Windows backend sees. Changes nothing.
//! `cargo run -p boombox-backend-win --example probe`

#[cfg(windows)]
#[tokio::main]
async fn main() {
    use boombox_core::AudioBackend;
    tracing_subscriber::fmt().with_env_filter("boombox_backend_win=debug").init();
    let backend = boombox_backend_win::WindowsBackend::start().await.expect("start");
    // SMTC answers a moment after the audio thread.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    for d in backend.devices().await.unwrap() {
        println!("DEVICE {:?} {:?} vol={} muted={} default={} id={}", d.name, d.kind, d.volume, d.muted, d.is_default, d.id);
    }
    for s in backend.streams().await.unwrap() {
        let media = s.media.as_ref().map(|m| {
            let art = m.artwork_url.as_ref().map(|a| a.len());
            format!("{:?} – {:?} [{:?}] art={art:?} next={}", m.title, m.artist, m.state, m.can_next)
        });
        println!("STREAM {} {:?} app_id={} vol={} on={:?} media={media:?}", s.id, s.app_name, s.app_id, s.volume, s.device_ids);
    }
    if let Some(mut levels) = backend.levels() {
        backend.set_metering(true);
        for _ in 0..10 {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            let l = *levels.borrow_and_update();
            println!("LEVELS {} {}", l.left, l.right);
        }
        backend.set_metering(false);
    }
}

#[cfg(not(windows))]
fn main() {}
