// SPDX-License-Identifier: Apache-2.0
//! Read-only: lists every SMTC media session Windows reports, raw.
//! `cargo run -p boombox-backend-win --example smtc`

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;

    let manager = Manager::RequestAsync()?.join()?;
    let current = manager.GetCurrentSession().ok().and_then(|s| s.SourceAppUserModelId().ok());
    println!("current: {current:?}");
    for (i, s) in manager.GetSessions()?.into_iter().enumerate() {
        let source = s.SourceAppUserModelId()?;
        let status = s.GetPlaybackInfo()?.PlaybackStatus()?;
        let props = s.TryGetMediaPropertiesAsync()?.join()?;
        println!("#{i} source={source} status={status:?} title={:?} artist={:?}", props.Title()?, props.Artist()?);
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {}
