// SPDX-License-Identifier: Apache-2.0
//! Engine behaviour against the mock backend.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::broadcast;

use crate::mock::{MockBackend, device, media};
use crate::model::{DeviceId, DeviceKind, MediaAction, PlaybackState, StreamId};
use crate::protocol::{Command, Event, VolumeTarget};
use crate::{Engine, EngineError, Store};

const SPEAKERS: &str = "alsa_output.speakers";
const JBL: &str = "bluez_output.jbl";
const DAC: &str = "alsa_output.usb-dac";

fn backend() -> Arc<MockBackend> {
    let b = MockBackend::new();
    let mut speakers = device(SPEAKERS, "Speakers", DeviceKind::Wired);
    speakers.is_default = true;
    b.add_device(speakers);
    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    b.add_device(device(DAC, "DAC", DeviceKind::Usb));
    Arc::new(b)
}

async fn start(b: &Arc<MockBackend>, store: Arc<Store>) -> Engine {
    Engine::start(b.clone(), store).await.unwrap()
}

fn mem_store() -> Arc<Store> {
    Arc::new(Store::open_in_memory().unwrap())
}

/// Waits until the engine broadcasts an event matching `pred`.
async fn wait_for(rx: &mut broadcast::Receiver<Event>, pred: impl Fn(&Event) -> bool) -> Event {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let ev = rx.recv().await.expect("event channel closed");
            if pred(&ev) {
                return ev;
            }
        }
    })
    .await
    .expect("timed out waiting for event")
}

/// Waits until the backend reports the stream on exactly `devices`.
async fn wait_on_set(b: &MockBackend, s: &StreamId, devices: &[&str]) {
    let mut want: Vec<DeviceId> = devices.iter().map(|d| DeviceId::from(*d)).collect();
    want.sort();
    tokio::time::timeout(Duration::from_secs(2), async {
        while b.stream(s).map(|s| s.device_ids) != Some(want.clone()) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("stream {s} never reached {devices:?}: {:?}", b.stream(s)));
}

/// Waits until the backend reports the stream on `device` alone.
async fn wait_on(b: &MockBackend, s: &StreamId, device: &str) {
    wait_on_set(b, s, &[device]).await;
}

async fn notice(rx: &mut broadcast::Receiver<Event>) -> String {
    match wait_for(rx, |e| matches!(e, Event::Notice { .. })).await {
        Event::Notice { text, .. } => text,
        _ => unreachable!(),
    }
}

/// Starts a stream in the backend and waits until the engine has seen it.
async fn play(engine: &Engine, b: &MockBackend, app: &str, media: Option<crate::model::MediaInfo>) -> StreamId {
    let (_, mut rx) = engine.snapshot_and_subscribe();
    let name = format!("{}{}", app[..1].to_uppercase(), &app[1..]);
    let id = b.add_stream(app, &name, media);
    wait_for(&mut rx, |e| matches!(e, Event::StreamStarted { stream } if stream.id == id)).await;
    id
}

fn is_route_to(ev: &Event, stream: &StreamId, device: &str) -> bool {
    matches!(ev, Event::RouteChanged { stream_id, device_ids, .. }
        if stream_id == stream && device_ids.len() == 1 && device_ids[0].as_str() == device)
}

#[tokio::test]
async fn route_moves_every_stream_of_the_app_and_is_saved() {
    let b = backend();
    let store = mem_store();
    let tab1 = b.add_stream("firefox", "Firefox", None);
    let tab2 = b.add_stream("firefox", "Firefox", None);
    let spotify = b.add_stream("spotify", "Spotify", None);
    let engine = start(&b, store.clone()).await;
    let (snap, mut rx) = engine.snapshot_and_subscribe();
    assert_eq!(snap.streams.len(), 3);
    assert_eq!(snap.devices.len(), 3);

    engine.handle(Command::Route { stream_id: tab1.clone(), device_ids: vec![JBL.into()], only_stream: None }).await.unwrap();
    wait_for(&mut rx, |e| is_route_to(e, &tab1, JBL)).await;
    wait_for(&mut rx, |e| is_route_to(e, &tab2, JBL)).await;
    assert_eq!(b.stream(&spotify).unwrap().device_ids[0].as_str(), SPEAKERS);

    let routes = store.routes().unwrap();
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].app_id.as_str(), "firefox");
    assert_eq!(routes[0].device_ids[0].as_str(), JBL);
}

#[tokio::test]
async fn saved_route_applies_when_the_app_starts_playing() {
    let b = backend();
    let store = mem_store();
    let engine = start(&b, store).await;
    let first = play(&engine, &b, "spotify", None).await;
    wait_on(&b, &first, SPEAKERS).await;
    engine.route(&first, &[DAC.into()]).await.unwrap();
    engine.set_volume(VolumeTarget::Stream(first.clone()), 40).await.unwrap();
    b.remove_stream(&first);

    let again = play(&engine, &b, "spotify", None).await;
    wait_on(&b, &again, DAC).await;
    tokio::time::timeout(Duration::from_secs(2), async {
        while b.stream(&again).unwrap().volume != 40 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("saved route volume was not applied");
}

#[tokio::test]
async fn saved_routes_survive_a_restart() {
    let b = backend();
    let store = mem_store();
    let s = b.add_stream("spotify", "Spotify", None);
    {
        let engine = start(&b, store.clone()).await;
        engine.route(&s, &[JBL.into()]).await.unwrap();
        wait_on(&b, &s, JBL).await;
    }
    // New session: the app plays again on the default device.
    let b2 = backend();
    let s2 = b2.add_stream("spotify", "Spotify", None);
    let _engine = start(&b2, store).await;
    wait_on(&b2, &s2, JBL).await;
}

#[tokio::test]
async fn disconnect_moves_to_fallback_and_reconnect_moves_back() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    wait_on(&b, &s, SPEAKERS).await;
    engine.route(&s, &[JBL.into()]).await.unwrap();
    wait_on(&b, &s, JBL).await;
    engine.set_fallback(Some(DAC.into())).await.unwrap();
    let (_, mut rx) = engine.snapshot_and_subscribe();

    b.remove_device(&JBL.into());
    wait_for(&mut rx, |e| matches!(e, Event::DeviceDisconnected { device_id } if device_id.as_str() == JBL)).await;
    let notice = wait_for(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
    let Event::Notice { text, .. } = notice else { unreachable!() };
    assert!(text.contains("JBL disconnected") && text.contains("DAC"), "{text}");
    wait_on(&b, &s, DAC).await;

    // The device is remembered while offline and the route is kept.
    let snap = engine.snapshot();
    let jbl = snap.devices.iter().find(|d| d.id.as_str() == JBL).unwrap();
    assert!(!jbl.connected);
    assert_eq!(snap.routes[0].device_ids[0].as_str(), JBL);

    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_for(&mut rx, |e| matches!(e, Event::DeviceConnected { device } if device.id.as_str() == JBL)).await;
    wait_on(&b, &s, JBL).await;
}

#[tokio::test]
async fn disconnect_without_fallback_leaves_os_default() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &[JBL.into()]).await.unwrap();
    wait_on(&b, &s, JBL).await;
    let (_, mut rx) = engine.snapshot_and_subscribe();
    b.remove_device(&JBL.into());
    let notice = wait_for(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
    let Event::Notice { text, .. } = notice else { unreachable!() };
    assert!(text.contains("default device"), "{text}");
    wait_on(&b, &s, SPEAKERS).await;
}

#[tokio::test]
async fn route_to_offline_device_is_saved_for_later() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    wait_on(&b, &s, SPEAKERS).await;
    b.remove_device(&JBL.into());
    tokio::time::sleep(Duration::from_millis(20)).await;
    let (_, mut rx) = engine.snapshot_and_subscribe();

    engine.route(&s, &[JBL.into()]).await.unwrap();
    let notice = wait_for(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
    let Event::Notice { text, .. } = notice else { unreachable!() };
    assert!(text.contains("offline"), "{text}");
    assert_eq!(b.stream(&s).unwrap().device_ids[0].as_str(), SPEAKERS);

    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_on(&b, &s, JBL).await;
}

#[tokio::test]
async fn unroute_forgets_and_returns_to_default() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &[JBL.into()]).await.unwrap();
    wait_on(&b, &s, JBL).await;
    engine.handle(Command::Unroute { stream_id: s.clone() }).await.unwrap();
    wait_on(&b, &s, SPEAKERS).await;
    assert!(engine.snapshot().routes.is_empty());
}

#[tokio::test]
async fn volume_and_media_events_reach_clients() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", Some(media("Song", "Artist", true))).await;
    let (_, mut rx) = engine.snapshot_and_subscribe();

    engine.set_volume(VolumeTarget::Stream(s.clone()), 40).await.unwrap();
    wait_for(&mut rx, |e| matches!(e, Event::VolumeChanged { level: 40, .. })).await;
    engine.set_volume(VolumeTarget::Stream(s.clone()), 150).await.unwrap();
    let ev = wait_for(&mut rx, |e| matches!(e, Event::VolumeChanged { .. })).await;
    assert!(matches!(ev, Event::VolumeChanged { level: 100, .. }), "clamped: {ev:?}");

    engine.set_volume(VolumeTarget::Device(JBL.into()), 30).await.unwrap();
    wait_for(&mut rx, |e| matches!(e, Event::VolumeChanged { target: VolumeTarget::Device(_), level: 30, .. })).await;

    engine.media(&s, MediaAction::PlayPause).await.unwrap();
    let ev = wait_for(&mut rx, |e| matches!(e, Event::TrackChanged { .. })).await;
    let Event::TrackChanged { media: Some(m), .. } = ev else { panic!("{ev:?}") };
    assert_eq!(m.state, PlaybackState::Paused);
}

#[tokio::test]
async fn bad_commands_are_rejected() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "game", None).await;

    let err = engine.route(&"nope".into(), &[JBL.into()]).await.unwrap_err();
    assert!(matches!(err, EngineError::UnknownStream(_)));
    let err = engine.route(&s, &["nope".into()]).await.unwrap_err();
    assert!(matches!(err, EngineError::UnknownDevice(_)));
    let err = engine.media(&s, MediaAction::Next).await.unwrap_err();
    assert!(matches!(err, EngineError::Backend(_)), "no media session: {err}");
    assert!(engine.set_fallback(Some("nope".into())).await.is_err());
    assert!(engine.handle(Command::Auth { token: "x".into() }).await.is_err());
    let err = engine.route(&s, &[]).await.unwrap_err();
    assert!(matches!(err, EngineError::InvalidCommand(_)));
}

#[tokio::test]
async fn route_to_several_devices_plays_on_all_of_them() {
    let b = backend();
    let store = mem_store();
    let engine = start(&b, store.clone()).await;
    let tab1 = play(&engine, &b, "firefox", None).await;
    let tab2 = play(&engine, &b, "firefox", None).await;

    // Duplicates and order don't matter.
    engine.route(&tab1, &[JBL.into(), DAC.into(), JBL.into()]).await.unwrap();
    wait_on_set(&b, &tab1, &[DAC, JBL]).await;
    wait_on_set(&b, &tab2, &[DAC, JBL]).await;
    let routes = store.routes().unwrap();
    assert_eq!(routes[0].device_ids, vec![DeviceId::from(DAC), DeviceId::from(JBL)]);

    // Routing back to one device replaces the set.
    engine.route(&tab2, &[SPEAKERS.into()]).await.unwrap();
    wait_on(&b, &tab1, SPEAKERS).await;
    assert_eq!(store.routes().unwrap()[0].device_ids, vec![DeviceId::from(SPEAKERS)]);
}

#[tokio::test]
async fn group_keeps_playing_when_one_member_disconnects() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    engine.set_fallback(Some(SPEAKERS.into())).await.unwrap();
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &[JBL.into(), DAC.into()]).await.unwrap();
    wait_on_set(&b, &s, &[DAC, JBL]).await;
    let (_, mut rx) = engine.snapshot_and_subscribe();

    b.remove_device(&JBL.into());
    let text = notice(&mut rx).await;
    assert!(text.contains("keeps playing on DAC"), "{text}");
    wait_on(&b, &s, DAC).await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(b.stream(&s).unwrap().device_ids, vec![DeviceId::from(DAC)], "not moved to the fallback");

    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_on_set(&b, &s, &[DAC, JBL]).await;
}

#[tokio::test]
async fn group_moves_to_fallback_when_every_member_is_gone_and_back_after() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    engine.set_fallback(Some(SPEAKERS.into())).await.unwrap();
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &[JBL.into(), DAC.into()]).await.unwrap();
    wait_on_set(&b, &s, &[DAC, JBL]).await;
    let (_, mut rx) = engine.snapshot_and_subscribe();

    b.remove_device(&JBL.into());
    b.remove_device(&DAC.into());
    wait_on(&b, &s, SPEAKERS).await;
    let text = notice(&mut rx).await;
    assert!(text.contains("keeps playing on DAC"), "first: {text}");
    let text = notice(&mut rx).await;
    assert!(text.contains("Moved Spotify to Speakers"), "second: {text}");

    b.add_device(device(DAC, "DAC", DeviceKind::Usb));
    wait_on(&b, &s, DAC).await;
    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_on_set(&b, &s, &[DAC, JBL]).await;
}

#[tokio::test]
async fn offline_members_join_the_group_when_they_connect() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    b.remove_device(&JBL.into());
    tokio::time::sleep(Duration::from_millis(20)).await;
    let (_, mut rx) = engine.snapshot_and_subscribe();

    engine.route(&s, &[JBL.into(), DAC.into()]).await.unwrap();
    let text = notice(&mut rx).await;
    assert!(text.contains("JBL is offline. Spotify will also play there"), "{text}");
    wait_on(&b, &s, DAC).await;

    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_on_set(&b, &s, &[DAC, JBL]).await;
    let text = notice(&mut rx).await;
    assert!(text.contains("JBL connected. Spotify is playing there again"), "{text}");
}

#[tokio::test]
async fn group_without_fallback_goes_to_the_default_when_every_member_is_gone() {
    // A group stream stays on its (now silent) group sink when its members
    // vanish, so the engine must hand it back to the OS itself.
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &[JBL.into(), DAC.into()]).await.unwrap();
    wait_on_set(&b, &s, &[DAC, JBL]).await;
    let (_, mut rx) = engine.snapshot_and_subscribe();

    b.remove_device(&JBL.into());
    b.remove_device(&DAC.into());
    let text = notice(&mut rx).await;
    assert!(text.contains("keeps playing on DAC"), "first: {text}");
    let text = notice(&mut rx).await;
    assert!(text.contains("moved to the default device"), "second: {text}");
    wait_on(&b, &s, SPEAKERS).await;

    b.add_device(device(DAC, "DAC", DeviceKind::Usb));
    wait_on(&b, &s, DAC).await;
    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_on_set(&b, &s, &[DAC, JBL]).await;
}

#[tokio::test]
async fn group_whose_fallback_member_leaves_last_goes_to_the_default() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    engine.set_fallback(Some(DAC.into())).await.unwrap();
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &[JBL.into(), DAC.into()]).await.unwrap();
    wait_on_set(&b, &s, &[DAC, JBL]).await;

    b.remove_device(&JBL.into());
    wait_on(&b, &s, DAC).await;
    b.remove_device(&DAC.into());
    wait_on(&b, &s, SPEAKERS).await;
}

#[tokio::test]
async fn setting_a_fallback_moves_apps_whose_devices_are_all_offline() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &[JBL.into()]).await.unwrap();
    wait_on(&b, &s, JBL).await;
    let (_, mut rx) = engine.snapshot_and_subscribe();
    b.remove_device(&JBL.into());
    assert!(notice(&mut rx).await.contains("moved to the default device"));
    wait_on(&b, &s, SPEAKERS).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(b.stream(&s).unwrap().device_ids, vec![DeviceId::from(SPEAKERS)]);

    engine.set_fallback(Some(DAC.into())).await.unwrap();
    wait_on(&b, &s, DAC).await;

    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_on(&b, &s, JBL).await;
}

#[tokio::test]
async fn resync_after_lag_reapplies_saved_routes() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &[JBL.into()]).await.unwrap();
    wait_on(&b, &s, JBL).await;

    // A Bluetooth blip during a burst of events: without yielding, so the
    // engine misses the removal and the reconnect and must resync.
    b.remove_device(&JBL.into());
    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    for _ in 0..400 {
        b.add_device(device(DAC, "DAC", DeviceKind::Usb));
    }
    assert_eq!(b.stream(&s).unwrap().device_ids, vec![DeviceId::from(SPEAKERS)]);
    wait_on(&b, &s, JBL).await;
}

#[tokio::test]
async fn reconnect_restores_a_stream_left_unlinked() {
    // Only one output: when it goes away the stream has nowhere to play.
    let b = Arc::new(MockBackend::new());
    let mut jbl = device(JBL, "JBL", DeviceKind::Bluetooth);
    jbl.is_default = true;
    b.add_device(jbl.clone());
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &[JBL.into()]).await.unwrap();
    b.remove_device(&JBL.into());
    wait_on_set(&b, &s, &[]).await;
    tokio::time::sleep(Duration::from_millis(20)).await;

    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_on(&b, &s, JBL).await;
}

/// Two tabs of one browser: routing one tab "only" leaves the other alone.
#[tokio::test]
async fn one_tab_routes_on_its_own() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let tab_a = play(&engine, &b, "firefox", None).await;
    let tab_b = play(&engine, &b, "firefox", None).await;
    wait_on(&b, &tab_a, SPEAKERS).await;
    wait_on(&b, &tab_b, SPEAKERS).await;

    engine.handle(Command::Route { stream_id: tab_a.clone(), device_ids: vec![JBL.into()], only_stream: Some(true) }).await.unwrap();
    wait_on(&b, &tab_a, JBL).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(b.stream(&tab_b).unwrap().device_ids, vec![DeviceId::from(SPEAKERS)], "the other tab stays");
    let snap = engine.snapshot();
    assert!(snap.routes.is_empty(), "nothing is saved for a single tab");
    assert!(snap.streams.iter().find(|s| s.id == tab_a).unwrap().pinned);
    assert!(!snap.streams.iter().find(|s| s.id == tab_b).unwrap().pinned);

    // Routing the app (the other tab) saves the app route but leaves the pinned tab.
    engine.route(&tab_b, &[DAC.into()]).await.unwrap();
    wait_on(&b, &tab_b, DAC).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(b.stream(&tab_a).unwrap().device_ids, vec![DeviceId::from(JBL)], "pinned tab keeps its speaker");

    // Reset on the pinned tab: it follows its app again.
    engine.unroute(&tab_a).await.unwrap();
    wait_on(&b, &tab_a, DAC).await;
    assert!(!engine.snapshot().streams.iter().find(|s| s.id == tab_a).unwrap().pinned);
}

/// A pinned tab falls back when its speaker goes and comes back with it.
#[tokio::test]
async fn a_pinned_tab_falls_back_and_comes_back() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let tab_a = play(&engine, &b, "firefox", None).await;
    let tab_b = play(&engine, &b, "firefox", None).await;
    engine.set_fallback(Some(DAC.into())).await.unwrap();
    engine.route_stream(&tab_a, &[JBL.into()]).await.unwrap();
    wait_on(&b, &tab_a, JBL).await;
    let (_, mut rx) = engine.snapshot_and_subscribe();

    b.remove_device(&JBL.into());
    wait_for(&mut rx, |e| matches!(e, Event::DeviceDisconnected { .. })).await;
    wait_on(&b, &tab_a, DAC).await;
    assert_eq!(b.stream(&tab_b).unwrap().device_ids, vec![DeviceId::from(SPEAKERS)]);

    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_for(&mut rx, |e| matches!(e, Event::DeviceConnected { .. })).await;
    wait_on(&b, &tab_a, JBL).await;

    // The pin ends with the stream.
    b.remove_stream(&tab_a);
    wait_for(&mut rx, |e| matches!(e, Event::StreamEnded { .. })).await;
}

async fn tab(engine: &Engine, b: &MockBackend, title: &str) -> StreamId {
    let (_, mut rx) = engine.snapshot_and_subscribe();
    let id = b.add_tab("firefox", "Firefox", title);
    wait_for(&mut rx, |e| matches!(e, Event::StreamStarted { stream } if stream.id == id)).await;
    id
}

fn is_pinned(engine: &Engine, s: &StreamId) -> bool {
    engine.snapshot().streams.iter().find(|x| &x.id == s).is_some_and(|x| x.pinned)
}

/// A YouTube playlist in one tab on the speaker, a video in another tab on
/// the headset: Firefox replaces the playlist tab's stream at every song.
#[tokio::test]
async fn the_next_song_of_a_playlist_stays_on_its_speaker() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let playlist = tab(&engine, &b, "(584) Song one - YouTube").await;
    let video = tab(&engine, &b, "Some video - YouTube").await;
    engine.route_stream(&playlist, &[JBL.into()]).await.unwrap();
    engine.route_stream(&video, &[DAC.into()]).await.unwrap();
    wait_on(&b, &playlist, JBL).await;
    wait_on(&b, &video, DAC).await;

    let (_, mut rx) = engine.snapshot_and_subscribe();
    b.remove_stream(&playlist);
    wait_for(&mut rx, |e| matches!(e, Event::StreamEnded { .. })).await;
    let next = tab(&engine, &b, "(584) Song two - YouTube").await;
    wait_on(&b, &next, JBL).await;
    assert!(is_pinned(&engine, &next));
    assert_eq!(b.stream(&video).unwrap().device_ids, vec![DeviceId::from(DAC)], "the other tab is untouched");
}

/// Pausing for a while also replaces the stream; resuming brings the same title back.
#[tokio::test]
async fn a_resumed_video_gets_its_speaker_back_but_a_new_tab_does_not() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let video = tab(&engine, &b, "(3) A long video - YouTube").await;
    engine.route_stream(&video, &[JBL.into()]).await.unwrap();
    wait_on(&b, &video, JBL).await;
    let (_, mut rx) = engine.snapshot_and_subscribe();
    b.remove_stream(&video);
    wait_for(&mut rx, |e| matches!(e, Event::StreamEnded { .. })).await;

    // A minute later: far past the hand-over window.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(60)).await;
    tokio::time::resume();

    let other = tab(&engine, &b, "Something else entirely").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!is_pinned(&engine, &other), "an unrelated tab doesn't take the pin");
    assert_eq!(b.stream(&other).unwrap().device_ids, vec![DeviceId::from(SPEAKERS)]);

    let resumed = tab(&engine, &b, "(4) A long video - YouTube").await;
    wait_on(&b, &resumed, JBL).await;
    assert!(is_pinned(&engine, &resumed));
}

/// The engine tells the backend in advance where new streams start, so they
/// can be born on the right device (Windows' audio policy does this natively).
#[tokio::test]
async fn birth_routes_follow_routes_pins_and_devices() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let spotify = play(&engine, &b, "spotify", None).await;
    engine.handle(Command::Route { stream_id: spotify, device_ids: vec![JBL.into()], only_stream: None }).await.unwrap();
    let birth = b.birth_routes();
    assert_eq!(birth.apps, vec![("spotify".into(), vec![DeviceId::from(JBL)])]);

    // A pinned tab ends: its next song should start on its speaker.
    let playlist = tab(&engine, &b, "Song one - YouTube").await;
    engine
        .handle(Command::Route { stream_id: playlist.clone(), device_ids: vec![DAC.into()], only_stream: Some(true) })
        .await
        .unwrap();
    let (_, mut rx) = engine.snapshot_and_subscribe();
    b.remove_stream(&playlist);
    wait_for(&mut rx, |e| matches!(e, Event::StreamEnded { .. })).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let birth = b.birth_routes();
    assert_eq!(birth.handovers.len(), 1);
    assert_eq!(birth.handovers[0].1, vec![DeviceId::from(DAC)]);
    assert_eq!(birth.titles[0].1, "song one - youtube");

    // The JBL goes away: Spotify's new streams start on the fallback instead.
    engine.handle(Command::SetFallback { device_id: Some(SPEAKERS.into()) }).await.unwrap();
    b.remove_device(&JBL.into());
    wait_for(&mut rx, |e| matches!(e, Event::DeviceDisconnected { .. })).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let apps = b.birth_routes().apps;
    assert_eq!(apps, vec![("spotify".into(), vec![DeviceId::from(SPEAKERS)])]);
}
