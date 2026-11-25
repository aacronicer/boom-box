// SPDX-License-Identifier: Apache-2.0
//! WebSocket sessions: authentication, commands, broadcasts and shutdown.

mod common;

use boombox_api::{CLOSE_AUTH_TIMEOUT, CLOSE_UNAUTHORIZED};
use boombox_core::protocol::{Event, PROTOCOL_VERSION};
use common::*;
use serde_json::json;

#[tokio::test]
async fn first_message_must_be_auth() {
    let h = start().await;
    let mut ws = connect(h.addr).await;
    send_json(&mut ws, json!({"type": "route", "req_id": 3, "stream_id": "x", "device_ids": ["y"]}))
        .await;
    match recv_event(&mut ws).await {
        Some(Event::Error { req_id: Some(3), .. }) => {}
        other => panic!("expected an error, got {other:?}"),
    }
    assert_eq!(expect_closed(&mut ws).await, Some(CLOSE_UNAUTHORIZED));
}

#[tokio::test]
async fn bad_token_is_rejected() {
    let h = start().await;
    let mut ws = connect(h.addr).await;
    send_json(&mut ws, json!({"type": "auth", "token": "not-a-real-token"})).await;
    match recv_event(&mut ws).await {
        Some(Event::Error { message, .. }) => assert!(message.contains("token"), "{message}"),
        other => panic!("expected an error, got {other:?}"),
    }
    assert_eq!(expect_closed(&mut ws).await, Some(CLOSE_UNAUTHORIZED));

    // Garbage instead of JSON is rejected too.
    let mut ws = connect(h.addr).await;
    send_text(&mut ws, "hello").await;
    assert_eq!(expect_closed(&mut ws).await, Some(CLOSE_UNAUTHORIZED));
}

#[tokio::test]
async fn silent_client_times_out() {
    let h = start().await;
    let mut ws = connect(h.addr).await;
    let started = std::time::Instant::now();
    assert_eq!(expect_closed(&mut ws).await, Some(CLOSE_AUTH_TIMEOUT));
    assert!(started.elapsed() >= std::time::Duration::from_secs(4));
}

#[tokio::test]
async fn welcome_then_snapshot() {
    let h = start().await;
    let token = h.pair("Pixel").await;
    let mut ws = connect(h.addr).await;
    send_json(&mut ws, json!({"type": "auth", "token": token})).await;
    match recv_event(&mut ws).await {
        Some(Event::Welcome { server_name, protocol_version }) => {
            assert_eq!(server_name, "Test Box");
            assert_eq!(protocol_version, PROTOCOL_VERSION);
        }
        other => panic!("expected welcome, got {other:?}"),
    }
    match recv_event(&mut ws).await {
        Some(Event::Snapshot(s)) => {
            assert_eq!(s.devices.len(), 2);
            assert_eq!(s.streams.len(), 1);
            assert_eq!(s.streams[0].app_id.as_str(), "spotify");
        }
        other => panic!("expected snapshot, got {other:?}"),
    }

    // A second auth is refused but keeps the session.
    send_json(&mut ws, json!({"type": "auth", "req_id": 1, "token": "x"})).await;
    match recv_event(&mut ws).await {
        Some(Event::Error { req_id: Some(1), .. }) => {}
        other => panic!("expected an error, got {other:?}"),
    }
}

#[tokio::test]
async fn route_acks_and_broadcasts() {
    let h = start().await;
    let (mut a, snapshot) = h.client("Phone A").await;
    let (mut b, _) = h.client("Phone B").await;
    let stream_id = snapshot.streams[0].id.clone();

    send_json(
        &mut a,
        json!({"type": "route", "req_id": 7, "stream_id": stream_id, "device_ids": [JBL]}),
    )
    .await;
    recv_until(&mut a, |e| matches!(e, Event::Ack { req_id: 7 })).await;

    let is_route = |e: &Event| {
        matches!(e, Event::RouteChanged { stream_id: s, device_ids, .. }
            if *s == stream_id && device_ids.len() == 1 && device_ids[0].as_str() == JBL)
    };
    // The saved-routes table changes first, then the stream actually moves.
    recv_until(&mut b, |e| matches!(e, Event::RoutesChanged { routes } if routes.len() == 1)).await;
    recv_until(&mut b, is_route).await;
    recv_until(&mut a, is_route).await;

    // Without a req_id there is no ack, but the broadcast still arrives.
    send_json(&mut a, json!({"type": "set_volume", "target": {"device": JBL}, "level": 30})).await;
    match recv_until(&mut a, |e| matches!(e, Event::VolumeChanged { .. } | Event::Ack { .. }))
        .await
    {
        Event::VolumeChanged { level: 30, .. } => {}
        other => panic!("expected volume_changed, got {other:?}"),
    }
}

#[tokio::test]
async fn bad_commands_return_errors() {
    let h = start().await;
    let (mut ws, _) = h.client("Phone").await;

    send_json(
        &mut ws,
        json!({"type": "route", "req_id": 9, "stream_id": "nope", "device_ids": [JBL]}),
    )
    .await;
    match recv_event(&mut ws).await {
        Some(Event::Error { req_id: Some(9), message }) => {
            assert!(message.contains("nope"), "{message}")
        }
        other => panic!("expected an error, got {other:?}"),
    }

    // Engine errors are reported even without a req_id.
    send_json(&mut ws, json!({"type": "forget_route", "app_id": "x"})).await;
    send_json(&mut ws, json!({"type": "unroute", "stream_id": "gone"})).await;
    match recv_event(&mut ws).await {
        Some(Event::Error { req_id: None, .. }) => {}
        other => panic!("expected an error, got {other:?}"),
    }

    // Malformed JSON: error, connection stays.
    send_text(&mut ws, "{not json").await;
    match recv_event(&mut ws).await {
        Some(Event::Error { req_id: None, .. }) => {}
        other => panic!("expected an error, got {other:?}"),
    }
    // Unknown command type: the req_id is still echoed.
    send_json(&mut ws, json!({"type": "launch_rockets", "req_id": 11})).await;
    match recv_event(&mut ws).await {
        Some(Event::Error { req_id: Some(11), .. }) => {}
        other => panic!("expected an error, got {other:?}"),
    }

    send_json(&mut ws, json!({"type": "set_fallback", "req_id": 12, "device_id": JBL})).await;
    recv_until(&mut ws, |e| matches!(e, Event::Ack { req_id: 12 })).await;
}

#[tokio::test]
async fn create_pairing_over_websocket() {
    let h = start().await;
    let (mut ws, _) = h.client("Desktop").await;
    send_json(&mut ws, json!({"type": "create_pairing", "req_id": 2})).await;
    let url = match recv_event(&mut ws).await {
        Some(Event::Pairing { url, expires_in_secs, qr_svg, on_network, firewall, .. }) => {
            assert_eq!(expires_in_secs, 300);
            assert!(qr_svg.contains("<svg"));
            // Bound to loopback: no phone could reach this link.
            assert!(!on_network);
            assert_eq!(firewall, None);
            url
        }
        other => panic!("expected pairing, got {other:?}"),
    };
    recv_until(&mut ws, |e| matches!(e, Event::Ack { req_id: 2 })).await;

    let prefix = format!("http://127.0.0.1:{}/pair?code=", h.addr.port());
    let code = url.strip_prefix(&prefix).unwrap_or_else(|| panic!("unexpected url {url}"));
    let body = json!({"code": code, "name": "Pixel"}).to_string();
    let resp = http(h.addr, "POST", "/pair", Some(&body)).await;
    assert_eq!(resp.status, 200, "{}", resp.body);
    // The desktop hears about it, to say so and show a fresh code.
    recv_until(&mut ws, |e| matches!(e, Event::ClientPaired { name } if name == "Pixel")).await;
}

/// A firewall that answers like ufw (can't tell) and records what it was asked.
struct FakeFirewall {
    calls: std::sync::Mutex<Vec<(u16, std::net::IpAddr)>>,
    cancel: bool,
}

impl boombox_core::network::Firewall for FakeFirewall {
    fn status(&self, _port: u16, _ip: std::net::IpAddr) -> Option<boombox_core::network::FirewallStatus> {
        Some(boombox_core::network::FirewallStatus { kind: boombox_core::network::FirewallKind::Ufw, phones_allowed: None })
    }
    fn allow_phones(&self, port: u16, ip: std::net::IpAddr) -> Result<String, boombox_core::network::FirewallError> {
        self.calls.lock().unwrap().push((port, ip));
        if self.cancel { Err(boombox_core::network::FirewallError::Cancelled) } else { Ok("192.168.1.0/24".into()) }
    }
}

async fn pairing_firewall(ws: &mut Ws, req_id: u32) -> (bool, Option<boombox_core::network::FirewallStatus>) {
    send_json(ws, json!({"type": "create_pairing", "req_id": req_id})).await;
    match recv_event(ws).await {
        Some(Event::Pairing { on_network, firewall, .. }) => (on_network, firewall),
        other => panic!("expected pairing, got {other:?}"),
    }
}

#[tokio::test]
async fn desktop_opens_the_firewall_for_phones() {
    use boombox_core::network::{FirewallKind, FirewallStatus};
    let fw = std::sync::Arc::new(FakeFirewall { calls: Default::default(), cancel: false });
    let h = start_with(Options { public_host: Some("192.168.1.40".into()), firewall: Some(fw.clone()), ..Default::default() }).await;
    let (mut ws, _) = h.client("Desktop").await;

    let (on_network, firewall) = pairing_firewall(&mut ws, 1).await;
    assert!(on_network);
    assert_eq!(firewall, Some(FirewallStatus { kind: FirewallKind::Ufw, phones_allowed: None }));
    recv_until(&mut ws, |e| matches!(e, Event::Ack { req_id: 1 })).await;

    send_json(&mut ws, json!({"type": "allow_phones", "req_id": 2})).await;
    recv_until(&mut ws, |e| matches!(e, Event::Ack { req_id: 2 })).await;
    assert_eq!(*fw.calls.lock().unwrap(), vec![(h.addr.port(), "192.168.1.40".parse().unwrap())]);

    // ufw can't be asked, but Boom Box remembers it opened it for this address.
    let (_, firewall) = pairing_firewall(&mut ws, 3).await;
    assert_eq!(firewall, Some(FirewallStatus { kind: FirewallKind::Ufw, phones_allowed: Some(true) }));
}

#[tokio::test]
async fn closing_the_password_prompt_changes_nothing() {
    let fw = std::sync::Arc::new(FakeFirewall { calls: Default::default(), cancel: true });
    let h = start_with(Options { public_host: Some("192.168.1.40".into()), firewall: Some(fw), ..Default::default() }).await;
    let (mut ws, _) = h.client("Desktop").await;
    send_json(&mut ws, json!({"type": "allow_phones", "req_id": 4})).await;
    match recv_until(&mut ws, |e| matches!(e, Event::Error { req_id: Some(4), .. })).await {
        Event::Error { message, .. } => assert!(message.contains("password prompt was closed"), "{message}"),
        _ => unreachable!(),
    }
    let (_, firewall) = pairing_firewall(&mut ws, 5).await;
    assert_eq!(firewall.and_then(|f| f.phones_allowed), None);
}

#[tokio::test]
async fn shutdown_closes_sessions() {
    let mut h = start().await;
    let (mut ws, _) = h.client("Phone").await;
    h.shutdown().await.unwrap();
    assert_eq!(expect_closed(&mut ws).await, Some(1001));
}

#[tokio::test]
async fn oversized_message_drops_only_that_client() {
    let h = start().await;
    let (mut big, _) = h.client("Big").await;
    let (mut other, _) = h.client("Other").await;
    let payload = format!(r#"{{"type":"forget_route","app_id":"{}"}}"#, "x".repeat(100 * 1024));
    // The server may reset the connection while the frame is still being written.
    let _ = futures::SinkExt::send(
        &mut big,
        tokio_tungstenite::tungstenite::Message::text(payload),
    )
    .await;
    expect_closed(&mut big).await;

    send_json(&mut other, json!({"type": "set_fallback", "req_id": 5, "device_id": null})).await;
    recv_until(&mut other, |e| matches!(e, Event::Ack { req_id: 5 })).await;
}

#[tokio::test]
async fn mdns_enabled_on_loopback_still_serves() {
    // The harness binds 127.0.0.1, so the advertisement itself is skipped;
    // this checks that `mdns: true` never gets in the way of serving.
    let mut h = start_with(Options { mdns: true, ..Default::default() }).await;
    let (mut ws, _) = h.client("Phone").await;
    h.shutdown().await.unwrap();
    assert_eq!(expect_closed(&mut ws).await, Some(1001));
}

#[tokio::test]
async fn a_phone_asks_and_the_desktop_approves() {
    let h = start().await;
    let (mut desk, _) = h.client("Desktop").await;

    let resp = http(h.addr, "POST", "/api/pair-requests", Some(&json!({"name": "iPhone · Home screen app"}).to_string())).await;
    assert_eq!(resp.status, 201, "{}", resp.body);
    let id = serde_json::from_str::<serde_json::Value>(&resp.body).unwrap()["id"].as_str().unwrap().to_owned();

    // The desktop is asked, with who and from where.
    match recv_until(&mut desk, |e| matches!(e, Event::PairRequest { .. })).await {
        Event::PairRequest { id: asked, name, address, expires_in_secs } => {
            assert_eq!((asked.as_str(), name.as_str(), address.as_str()), (id.as_str(), "iPhone · Home screen app", "127.0.0.1"));
            assert_eq!(expires_in_secs, 120);
        }
        _ => unreachable!(),
    }
    let poll = http(h.addr, "GET", &format!("/api/pair-requests/{id}"), None).await;
    assert!(poll.body.contains(r#""status":"waiting""#), "{}", poll.body);

    send_json(&mut desk, json!({"type": "answer_pair_request", "req_id": 1, "id": id, "allow": true})).await;
    recv_until(&mut desk, |e| matches!(e, Event::Ack { req_id: 1 })).await;
    recv_until(&mut desk, |e| matches!(e, Event::ClientPaired { name } if name == "iPhone · Home screen app")).await;

    // The phone collects its token once, and it works.
    let poll = http(h.addr, "GET", &format!("/api/pair-requests/{id}"), None).await;
    let v: serde_json::Value = serde_json::from_str(&poll.body).unwrap();
    assert_eq!(v["status"], "approved", "{}", poll.body);
    assert_eq!(v["server_name"], "Test Box");
    let token = v["token"].as_str().unwrap().to_owned();
    let again = http(h.addr, "GET", &format!("/api/pair-requests/{id}"), None).await;
    assert!(again.body.contains(r#""status":"expired""#), "handed over once: {}", again.body);

    let mut phone = connect(h.addr).await;
    send_json(&mut phone, json!({"type": "auth", "token": token})).await;
    assert!(matches!(recv_event(&mut phone).await, Some(Event::Welcome { .. })));
}

#[tokio::test]
async fn a_refused_request_gets_no_token() {
    let h = start().await;
    let (mut desk, _) = h.client("Desktop").await;
    let resp = http(h.addr, "POST", "/api/pair-requests", Some(r#"{"name":"Stranger"}"#)).await;
    let id = serde_json::from_str::<serde_json::Value>(&resp.body).unwrap()["id"].as_str().unwrap().to_owned();
    recv_until(&mut desk, |e| matches!(e, Event::PairRequest { .. })).await;
    send_json(&mut desk, json!({"type": "answer_pair_request", "req_id": 2, "id": id, "allow": false})).await;
    recv_until(&mut desk, |e| matches!(e, Event::PairRequestClosed { .. })).await;
    let poll = http(h.addr, "GET", &format!("/api/pair-requests/{id}"), None).await;
    assert!(poll.body.contains(r#""status":"denied""#), "{}", poll.body);
    assert!(!poll.body.contains("token"));
    // Answering again fails.
    send_json(&mut desk, json!({"type": "answer_pair_request", "req_id": 3, "id": id, "allow": true})).await;
    recv_until(&mut desk, |e| matches!(e, Event::Error { req_id: Some(3), .. })).await;
}

#[tokio::test]
async fn pair_by_typing_the_six_digits() {
    let h = start().await;
    let (mut desk, _) = h.client("Desktop").await;
    send_json(&mut desk, json!({"type": "create_pairing", "req_id": 1})).await;
    let pin = match recv_event(&mut desk).await {
        Some(Event::Pairing { pin, .. }) => pin,
        other => panic!("expected pairing, got {other:?}"),
    };
    assert!(pin.len() == 6 && pin.chars().all(|c| c.is_ascii_digit()), "{pin}");
    let wrong = if pin == "123456" { "654321" } else { "123456" };
    let resp = http(h.addr, "POST", "/pair", Some(&json!({"pin": wrong, "name": "Pixel"}).to_string())).await;
    assert_eq!(resp.status, 401);
    let resp = http(h.addr, "POST", "/pair", Some(&json!({"pin": pin, "name": "Pixel"}).to_string())).await;
    assert_eq!(resp.status, 200, "{}", resp.body);
    recv_until(&mut desk, |e| matches!(e, Event::ClientPaired { name } if name == "Pixel")).await;
}
