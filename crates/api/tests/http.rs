// SPDX-License-Identifier: Apache-2.0
//! HTTP routes: pairing, info, static files and the local token.

mod common;

use std::time::Duration;

use boombox_api::hash_secret;
use boombox_core::protocol::{Event, PROTOCOL_VERSION};
use common::*;
use serde_json::json;

#[tokio::test]
async fn info_needs_no_auth() {
    let h = start().await;
    let resp = http(h.addr, "GET", "/api/info", None).await;
    assert_eq!(resp.status, 200);
    let body = resp.json();
    assert_eq!(body["server_name"], "Test Box");
    assert_eq!(body["protocol_version"], PROTOCOL_VERSION);

    let resp = http(h.addr, "GET", "/api/nope", None).await;
    assert_eq!(resp.status, 404);
}

#[tokio::test]
async fn full_pairing_flow() {
    let h = start().await;
    let pairing = h.api.create_pairing(h.addr.port()).unwrap();
    assert_eq!(
        pairing.url,
        format!("http://127.0.0.1:{}/pair?code={}", h.addr.port(), pairing.code)
    );
    assert!(pairing.code.len() >= 22);
    assert_eq!(pairing.expires_in_secs, 300);
    assert!(pairing.qr_svg.contains("<svg"));
    assert!(!pairing.qr_terminal.is_empty());

    let body = json!({"code": pairing.code, "name": "  Pixel\u{7} 8 "}).to_string();
    let resp = http(h.addr, "POST", "/pair", Some(&body)).await;
    assert_eq!(resp.status, 200, "{}", resp.body);
    let json = resp.json();
    assert_eq!(json["server_name"], "Test Box");
    let token = json["token"].as_str().unwrap().to_owned();
    assert_eq!(token.len(), 43);

    // Only the hash is stored, under the sanitized name.
    let client = h.store.client_by_token_hash(&hash_secret(&token)).unwrap().unwrap();
    assert_eq!(client.name, "Pixel 8");
    assert!(h.store.clients().unwrap().iter().all(|c| c.name != token));

    let mut ws = connect(h.addr).await;
    send_json(&mut ws, json!({"type": "auth", "token": token})).await;
    assert!(matches!(recv_event(&mut ws).await, Some(Event::Welcome { .. })));
    assert!(matches!(recv_event(&mut ws).await, Some(Event::Snapshot(_))));
}

#[tokio::test]
async fn pairing_codes_are_single_use() {
    let h = start().await;
    let pairing = h.api.create_pairing(h.addr.port()).unwrap();
    let body = json!({"code": pairing.code, "name": "A"}).to_string();
    assert_eq!(http(h.addr, "POST", "/pair", Some(&body)).await.status, 200);
    let again = http(h.addr, "POST", "/pair", Some(&body)).await;
    assert_eq!(again.status, 401);
    assert!(again.json()["error"].is_string());

    let wrong = json!({"code": "AAAAAAAAAAAAAAAAAAAAAA", "name": "B"}).to_string();
    assert_eq!(http(h.addr, "POST", "/pair", Some(&wrong)).await.status, 401);
}

#[tokio::test]
async fn expired_codes_fail() {
    let h = start_with(Options { pairing_ttl: Some(Duration::from_millis(50)), ..Default::default() })
        .await;
    let pairing = h.api.create_pairing(h.addr.port()).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let body = json!({"code": pairing.code, "name": "Late"}).to_string();
    let resp = http(h.addr, "POST", "/pair", Some(&body)).await;
    assert_eq!(resp.status, 401);
    assert!(resp.body.contains("expired"), "{}", resp.body);
}

#[tokio::test]
async fn bad_pair_requests() {
    let h = start().await;
    assert_eq!(http(h.addr, "POST", "/pair", Some("{nope")).await.status, 400);
    assert_eq!(http(h.addr, "POST", "/pair", Some(r#"{"name":"x"}"#)).await.status, 400);
    assert_eq!(http(h.addr, "POST", "/pair", Some(r#"{"code":"  "}"#)).await.status, 400);

    let huge = format!(r#"{{"code":"x","name":"{}"}}"#, "a".repeat(64 * 1024));
    let resp = http(h.addr, "POST", "/pair", Some(&huge)).await;
    assert_eq!(resp.status, 413);
}

#[tokio::test]
async fn local_token_is_stable_and_private() {
    let h = start().await;
    let first = h.api.ensure_local_token().unwrap();
    let second = h.api.ensure_local_token().unwrap();
    assert_eq!(first, second);

    let path = h.api.config().data_dir.join("local-token");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let client = h.store.client_by_token_hash(&hash_secret(&first)).unwrap().unwrap();
    assert_eq!(client.name, "This computer");

    // The local token authenticates like any other.
    let mut ws = connect(h.addr).await;
    send_json(&mut ws, json!({"type": "auth", "token": first})).await;
    assert!(matches!(recv_event(&mut ws).await, Some(Event::Welcome { .. })));

    // A token the database does not know is replaced.
    std::fs::write(&path, "forged\n").unwrap();
    let third = h.api.ensure_local_token().unwrap();
    assert_ne!(third, "forged");
    assert_ne!(third, first);
    assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), third);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[tokio::test]
async fn serves_spa_with_fallback() {
    let web = TempDir::new("web");
    std::fs::write(web.path().join("index.html"), "<!doctype html><p>boombox app</p>").unwrap();
    std::fs::create_dir_all(web.path().join("assets")).unwrap();
    std::fs::write(web.path().join("assets/app.js"), "console.log('hi')").unwrap();
    let h = start_with(Options { web_dir: Some(web.path().to_owned()), ..Default::default() }).await;

    let resp = http(h.addr, "GET", "/", None).await;
    assert_eq!(resp.status, 200);
    assert!(resp.body.contains("boombox app"));

    let resp = http(h.addr, "GET", "/assets/app.js", None).await;
    assert_eq!(resp.status, 200);
    assert!(resp.body.contains("console.log"));
    assert!(resp.header("content-type").unwrap().contains("javascript"));

    for path in ["/pair?code=abc", "/devices/42", "/missing.png"] {
        let resp = http(h.addr, "GET", path, None).await;
        assert_eq!(resp.status, 200, "{path}");
        assert!(resp.body.contains("boombox app"), "{path}: {}", resp.body);
    }

    // No permissive CORS.
    let resp = http(h.addr, "GET", "/api/info", None).await;
    assert!(resp.header("access-control-allow-origin").is_none());
}

#[tokio::test]
async fn placeholder_without_ui() {
    let empty = TempDir::new("empty-web");
    let h = start_with(Options { web_dir: Some(empty.path().to_owned()), ..Default::default() })
        .await;
    for path in ["/", "/pair?code=abc"] {
        let resp = http(h.addr, "GET", path, None).await;
        assert_eq!(resp.status, 200);
        assert!(resp.body.contains("not been built"), "{path}: {}", resp.body);
    }
    let h = start().await;
    let resp = http(h.addr, "GET", "/", None).await;
    assert!(resp.body.contains("not been built"));
}

/// Browsers must re-check the page itself after an update (the desktop
/// window kept an old page otherwise), but may keep hashed assets for good.
#[tokio::test]
async fn the_page_is_always_rechecked_and_hashed_assets_are_kept() {
    let web = TempDir::new("cache");
    std::fs::create_dir_all(web.path().join("assets")).unwrap();
    std::fs::write(web.path().join("index.html"), "<!doctype html><p>boombox app</p>").unwrap();
    std::fs::write(web.path().join("assets/index-2ibwnWqT.js"), "console.log(1)").unwrap();
    std::fs::write(web.path().join("manifest.webmanifest"), "{}").unwrap();
    let h = start_with(Options { web_dir: Some(web.path().to_owned()), ..Default::default() }).await;
    let cache = |r: &HttpResponse| {
        r.headers.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("cache-control:").map(|v| v.trim().to_owned()))
    };

    for page in ["/", "/index.html", "/pair?code=x", "/manifest.webmanifest"] {
        let r = http(h.addr, "GET", page, None).await;
        assert_eq!(r.status, 200, "{page}");
        assert_eq!(cache(&r).as_deref(), Some("no-cache"), "{page}");
    }
    let r = http(h.addr, "GET", "/assets/index-2ibwnWqT.js", None).await;
    assert_eq!(cache(&r).as_deref(), Some("public, max-age=31536000, immutable"));
    // A route that says how to cache itself keeps its own header.
    let r = http(h.addr, "POST", "/pair", Some(r#"{"code":"nope","name":"x"}"#)).await;
    assert_ne!(cache(&r).as_deref(), Some("public, max-age=31536000, immutable"));
}
