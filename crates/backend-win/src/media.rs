// SPDX-License-Identifier: Apache-2.0
//! Now playing and media keys through SMTC (System Media Transport Controls):
//! the sessions Windows shows in its volume flyout and on the lock screen.
//!
//! A dedicated thread (COM, multithreaded) reads every session's metadata
//! and playback state, publishes them as [`MediaSession`]s and runs media
//! commands. It rescans every [`POLL`], when the session list changes, and
//! right after a command.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

use base64::Engine as _;
use boombox_core::model::{MediaAction, MediaInfo, PlaybackState};
use tokio::sync::{oneshot, watch};
use tracing::{debug, warn};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use crate::model::MediaSession;

const POLL: Duration = Duration::from_secs(1);
/// After a command, give the app a moment to update its session.
const SETTLE: Duration = Duration::from_millis(250);
/// Artwork bigger than this is left out (the phone gets it with every update).
const MAX_ARTWORK_BYTES: u32 = 256 * 1024;

pub enum Msg {
    Wake,
    Action { source: String, action: MediaAction, reply: oneshot::Sender<Result<(), String>> },
    Quit,
}

pub type Sender = mpsc::Sender<Msg>;

pub fn spawn(sessions: watch::Sender<Vec<MediaSession>>) -> std::io::Result<Sender> {
    let (tx, rx) = mpsc::channel();
    let wake = tx.clone();
    std::thread::Builder::new().name("boombox-smtc".into()).spawn(move || {
        // SAFETY: COM init for this thread, undone at the end.
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            warn!("SMTC unavailable, no media info or controls: COM: {e}");
            return;
        }
        match Manager::RequestAsync().and_then(|op| op.join()) {
            Ok(manager) => {
                let token = manager
                    .SessionsChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = wake.send(Msg::Wake);
                        Ok(())
                    }))
                    .ok();
                run(&manager, &rx, &sessions);
                if let Some(t) = token {
                    let _ = manager.RemoveSessionsChanged(t);
                }
            }
            Err(e) => warn!("SMTC unavailable, no media info or controls: {e}"),
        }
        // SAFETY: every WinRT object of this thread has been dropped.
        unsafe { CoUninitialize() };
    })?;
    Ok(tx)
}

/// Artwork cache: (source, title, artist, album) → data URL.
type ArtCache = HashMap<(String, String, String, String), Option<String>>;

fn run(manager: &Manager, rx: &mpsc::Receiver<Msg>, out: &watch::Sender<Vec<MediaSession>>) {
    let mut art = ArtCache::new();
    loop {
        let list = scan(manager, &mut art);
        out.send_if_modified(|old| {
            if *old == list {
                false
            } else {
                *old = list;
                true
            }
        });
        match rx.recv_timeout(POLL) {
            Ok(Msg::Wake) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(Msg::Action { source, action, reply }) => {
                let _ = reply.send(act(manager, &source, action));
                std::thread::sleep(SETTLE);
            }
            Ok(Msg::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn sessions(manager: &Manager) -> Vec<Session> {
    manager.GetSessions().map(|v| v.into_iter().collect()).unwrap_or_default()
}

fn act(manager: &Manager, source: &str, action: MediaAction) -> Result<(), String> {
    let session = sessions(manager)
        .into_iter()
        .find(|s| s.SourceAppUserModelId().is_ok_and(|id| id == source))
        .ok_or_else(|| "the app's media session is gone".to_owned())?;
    let op = match action {
        MediaAction::Play => session.TryPlayAsync(),
        MediaAction::Pause => session.TryPauseAsync(),
        MediaAction::PlayPause => session.TryTogglePlayPauseAsync(),
        MediaAction::Next => session.TrySkipNextAsync(),
        MediaAction::Previous => session.TrySkipPreviousAsync(),
    };
    match op.and_then(|op| op.join()) {
        Ok(true) => Ok(()),
        Ok(false) => Err("the app refused the media command".to_owned()),
        Err(e) => Err(e.message()),
    }
}

fn state_of(status: Status) -> PlaybackState {
    match status {
        Status::Playing => PlaybackState::Playing,
        Status::Paused => PlaybackState::Paused,
        _ => PlaybackState::Stopped,
    }
}

fn non_empty(s: windows::core::Result<windows::core::HSTRING>) -> Option<String> {
    s.ok().map(|h| h.to_string_lossy()).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn scan(manager: &Manager, art: &mut ArtCache) -> Vec<MediaSession> {
    let mut out = Vec::new();
    let mut used = Vec::new();
    for session in sessions(manager) {
        let Some(source) = non_empty(session.SourceAppUserModelId()) else { continue };
        let Ok(info) = session.GetPlaybackInfo() else { continue };
        let state = info.PlaybackStatus().map(state_of).unwrap_or(PlaybackState::Stopped);
        let controls = info.Controls().ok();
        let can = |f: fn(&windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackControls) -> windows::core::Result<bool>| {
            controls.as_ref().and_then(|c| f(c).ok()).unwrap_or(false)
        };
        let props = session.TryGetMediaPropertiesAsync().and_then(|op| op.join()).ok();
        let title = props.as_ref().and_then(|p| non_empty(p.Title()));
        let artist = props.as_ref().and_then(|p| non_empty(p.Artist()));
        let album = props.as_ref().and_then(|p| non_empty(p.AlbumTitle()));
        let key = (
            source.clone(),
            title.clone().unwrap_or_default(),
            artist.clone().unwrap_or_default(),
            album.clone().unwrap_or_default(),
        );
        let artwork_url = match art.get(&key) {
            Some(a) => a.clone(),
            None => {
                let a = props.as_ref().and_then(|p| p.Thumbnail().ok()).and_then(|t| read_artwork(&t));
                art.insert(key.clone(), a.clone());
                a
            }
        };
        used.push(key);
        out.push(MediaSession {
            source,
            media: MediaInfo {
                title,
                artist,
                album,
                artwork_url,
                state,
                can_play: can(|c| c.IsPlayEnabled()),
                can_pause: can(|c| c.IsPauseEnabled()),
                can_next: can(|c| c.IsNextEnabled()),
                can_previous: can(|c| c.IsPreviousEnabled()),
            },
        });
    }
    art.retain(|k, _| used.contains(k));
    out
}

/// The thumbnail as a `data:` URL (phones can't reach anything local).
fn read_artwork(thumb: &IRandomAccessStreamReference) -> Option<String> {
    let read = || -> windows::core::Result<Option<String>> {
        let stream = thumb.OpenReadAsync()?.join()?;
        let size = stream.Size()?;
        if size == 0 || size > u64::from(MAX_ARTWORK_BYTES) {
            return Ok(None);
        }
        let content_type = stream.ContentType().map(|t| t.to_string_lossy()).unwrap_or_default();
        let content_type = if content_type.starts_with("image/") { content_type } else { "image/png".to_owned() };
        let reader = DataReader::CreateDataReader(&stream)?;
        let loaded = reader.LoadAsync(size as u32)?.join()?;
        let mut bytes = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut bytes)?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Ok(Some(format!("data:{content_type};base64,{b64}")))
    };
    read().unwrap_or_else(|e| {
        debug!("cannot read SMTC artwork: {e}");
        None
    })
}
