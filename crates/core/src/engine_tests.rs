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

/// Waits until the backend reports the stream on `device`.
async fn wait_on(b: &MockBackend, s: &StreamId, device: &str) {
    let want = DeviceId::from(device);
    tokio::time::timeout(Duration::from_secs(2), async {
        while b.stream(s).and_then(|s| s.device_id) != Some(want.clone()) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("stream {s} never reached {device}: {:?}", b.stream(s)));
}

/// Starts a stream in the backend and waits until the engine has seen it.
async fn play(engine: &Engine, b: &MockBackend, app: &str, media: Option<crate::model::MediaInfo>) -> StreamId {
    let (_, mut rx) = engine.snapshot_and_subscribe();
    let id = b.add_stream(app, &app[..1].to_uppercase().to_string(), media);
    wait_for(&mut rx, |e| matches!(e, Event::StreamStarted { stream } if stream.id == id)).await;
    id
}

fn is_route_to(ev: &Event, stream: &StreamId, device: &str) -> bool {
    matches!(ev, Event::RouteChanged { stream_id, device_id: Some(d), .. }
        if stream_id == stream && d.as_str() == device)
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

    engine.handle(Command::Route { stream_id: tab1.clone(), device_id: JBL.into() }).await.unwrap();
    wait_for(&mut rx, |e| is_route_to(e, &tab1, JBL)).await;
    wait_for(&mut rx, |e| is_route_to(e, &tab2, JBL)).await;
    assert_eq!(b.stream(&spotify).unwrap().device_id.unwrap().as_str(), SPEAKERS);

    let routes = store.routes().unwrap();
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].app_id.as_str(), "firefox");
    assert_eq!(routes[0].device_id.as_str(), JBL);
}

#[tokio::test]
async fn saved_route_applies_when_the_app_starts_playing() {
    let b = backend();
    let store = mem_store();
    let engine = start(&b, store).await;
    let first = play(&engine, &b, "spotify", None).await;
    wait_on(&b, &first, SPEAKERS).await;
    engine.route(&first, &DAC.into()).await.unwrap();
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
        engine.route(&s, &JBL.into()).await.unwrap();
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
    engine.route(&s, &JBL.into()).await.unwrap();
    wait_on(&b, &s, JBL).await;
    engine.set_fallback(Some(DAC.into())).unwrap();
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
    assert_eq!(snap.routes[0].device_id.as_str(), JBL);

    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_for(&mut rx, |e| matches!(e, Event::DeviceConnected { device } if device.id.as_str() == JBL)).await;
    wait_on(&b, &s, JBL).await;
}

#[tokio::test]
async fn disconnect_without_fallback_leaves_os_default() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &JBL.into()).await.unwrap();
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

    engine.route(&s, &JBL.into()).await.unwrap();
    let notice = wait_for(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
    let Event::Notice { text, .. } = notice else { unreachable!() };
    assert!(text.contains("offline"), "{text}");
    assert_eq!(b.stream(&s).unwrap().device_id.unwrap().as_str(), SPEAKERS);

    b.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    wait_on(&b, &s, JBL).await;
}

#[tokio::test]
async fn unroute_forgets_and_returns_to_default() {
    let b = backend();
    let engine = start(&b, mem_store()).await;
    let s = play(&engine, &b, "spotify", None).await;
    engine.route(&s, &JBL.into()).await.unwrap();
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

    let err = engine.route(&"nope".into(), &JBL.into()).await.unwrap_err();
    assert!(matches!(err, EngineError::UnknownStream(_)));
    let err = engine.route(&s, &"nope".into()).await.unwrap_err();
    assert!(matches!(err, EngineError::UnknownDevice(_)));
    let err = engine.media(&s, MediaAction::Next).await.unwrap_err();
    assert!(matches!(err, EngineError::Backend(_)), "no media session: {err}");
    assert!(engine.set_fallback(Some("nope".into())).is_err());
    assert!(engine.handle(Command::Auth { token: "x".into() }).await.is_err());
}
