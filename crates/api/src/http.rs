// SPDX-License-Identifier: Apache-2.0
//! HTTP routes: `/ws`, `POST /pair`, `/api/info` and the static web UI.

use std::net::SocketAddr;
use std::path::Path;

use axum::body::Bytes;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, DefaultBodyLimit, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use boombox_core::protocol::{Event, PROTOCOL_VERSION};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};
use tower_http::services::{ServeDir, ServeFile};
use tracing::{info, warn};

use crate::ApiServer;
use crate::auth::{RedeemError, hash_secret, new_token, sanitize_name};
use crate::ws::{MAX_MESSAGE_BYTES, SessionGuard, run_session};

/// Largest accepted `POST /pair` body.
const PAIR_BODY_LIMIT: usize = 4 * 1024;

#[derive(Clone)]
struct AppState {
    api: ApiServer,
    shutdown: watch::Receiver<bool>,
    /// Cloned into every WebSocket session; see [`SessionGuard`].
    sessions: mpsc::Sender<()>,
}

#[derive(Deserialize)]
struct PairRequest {
    /// The code from the QR link…
    #[serde(default)]
    code: String,
    /// …or its 6-digit twin, typed in.
    #[serde(default)]
    pin: String,
    #[serde(default)]
    name: String,
}

#[derive(Serialize)]
struct PairResponse {
    token: String,
    server_name: String,
}

#[derive(Serialize)]
struct InfoResponse {
    server_name: String,
    protocol_version: u32,
}

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

pub(crate) fn router(
    api: ApiServer,
    shutdown: watch::Receiver<bool>,
    sessions: mpsc::Sender<()>,
) -> Router {
    let web_dir = api.inner.config.web_dir.clone();
    let state = AppState { api, shutdown, sessions };

    let api_routes = Router::new()
        .route("/ws", get(ws_handler))
        .route("/api/info", get(info_handler))
        .route(
            "/api/pair-requests",
            post(pair_request_handler).layer(DefaultBodyLimit::max(PAIR_BODY_LIMIT)),
        )
        .route("/api/pair-requests/{id}", get(pair_request_status_handler))
        .route("/api/{*rest}", any(api_not_found));

    let pair = post(pair_handler).layer(DefaultBodyLimit::max(PAIR_BODY_LIMIT));
    match web_dir.filter(|dir| has_ui(Some(dir))) {
        Some(dir) => {
            let index = dir.join("index.html");
            let spa = ServeDir::new(&dir).fallback(ServeFile::new(&index));
            api_routes
                .route("/pair", pair.fallback_service(spa.clone()))
                .fallback_service(spa)
                .with_state(state)
                .layer(axum::middleware::from_fn(cache_headers))
        }
        None => api_routes
            .route("/pair", pair.fallback(ui_missing))
            .fallback(ui_missing)
            .with_state(state),
    }
}

async fn ws_handler(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    ws: WebSocketUpgrade,
) -> Response {
    ws.max_message_size(MAX_MESSAGE_BYTES)
        .max_frame_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| {
            let guard = SessionGuard(state.sessions);
            run_session(state.api, socket, peer, state.shutdown, guard)
        })
}

async fn info_handler(State(state): State<AppState>) -> Json<InfoResponse> {
    Json(InfoResponse {
        server_name: state.api.inner.config.server_name.clone(),
        protocol_version: PROTOCOL_VERSION,
    })
}

async fn api_not_found() -> Response {
    json_error(StatusCode::NOT_FOUND, "not found")
}

async fn pair_handler(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: Bytes,
) -> Response {
    let Ok(req) = serde_json::from_slice::<PairRequest>(&body) else {
        return json_error(StatusCode::BAD_REQUEST, "expected JSON {\"code\", \"name\"}");
    };
    let (code, pin) = (req.code.trim(), req.pin.trim());
    let redeemed = match (code.is_empty(), pin.is_empty()) {
        (false, _) => state.api.pairing_codes().redeem(code),
        (true, false) => state.api.pairing_codes().redeem_pin(pin),
        (true, true) => return json_error(StatusCode::BAD_REQUEST, "missing pairing code"),
    };
    if let Err(e) = redeemed {
        warn!(%peer, "pairing refused: {e}");
        let message = match e {
            RedeemError::Expired => "pairing code expired; create a new one",
            RedeemError::Unknown => "invalid or already used pairing code",
        };
        return json_error(StatusCode::UNAUTHORIZED, message);
    }

    let name = sanitize_name(&req.name);
    let token = match new_token() {
        Ok(token) => token,
        Err(e) => {
            warn!("creating a client token failed: {e:#}");
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, "could not create a token");
        }
    };
    // SQLite may wait on its busy timeout; keep it off the async workers.
    let store = state.api.inner.store.clone();
    let (hash, client_name) = (hash_secret(&token), name.clone());
    let saved = tokio::task::spawn_blocking(move || store.add_client(&hash, &client_name))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r.map_err(|e| e.to_string()));
    if let Err(e) = saved {
        warn!("saving a paired client failed: {e}");
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, "could not save the pairing");
    }
    info!(%peer, client = %name, "paired a new client");
    // The pairing dialog says so and shows a fresh code for the next phone.
    state.api.inner.engine.announce(Event::ClientPaired { name: name.clone() });
    let body = PairResponse { token, server_name: state.api.inner.config.server_name.clone() };
    ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

#[derive(Deserialize)]
struct PairRequestBody {
    #[serde(default)]
    name: String,
}

#[derive(Serialize)]
struct PairRequestCreated {
    id: String,
    expires_in_secs: u32,
}

/// What `GET /api/pair-requests/{id}` answers.
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum PairRequestStatus {
    Waiting,
    Approved { token: String, server_name: String },
    Denied,
    Expired,
}

/// `POST /api/pair-requests {name}`: ask the paired screens to let this device in.
async fn pair_request_handler(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: Bytes,
) -> Response {
    let name = serde_json::from_slice::<PairRequestBody>(&body).map(|b| sanitize_name(&b.name)).unwrap_or_else(|_| sanitize_name(""));
    let created = state.api.pair_requests().create(name.clone(), peer.ip());
    let (id, replaced) = match created {
        Ok(Some(x)) => x,
        Ok(None) => return json_error(StatusCode::TOO_MANY_REQUESTS, "too many pairing requests; try again in a minute"),
        Err(e) => {
            warn!("creating a pairing request failed: {e:#}");
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, "could not create the request");
        }
    };
    let engine = &state.api.inner.engine;
    if let Some(old) = replaced {
        engine.announce(Event::PairRequestClosed { id: old });
    }
    let expires_in_secs = u32::try_from(crate::approval::REQUEST_TTL.as_secs()).unwrap_or(u32::MAX);
    info!(%peer, client = %name, "pairing requested");
    engine.announce(Event::PairRequest { id: id.clone(), name, address: peer.ip().to_string(), expires_in_secs });
    (StatusCode::CREATED, [(header::CACHE_CONTROL, "no-store")], Json(PairRequestCreated { id, expires_in_secs }))
        .into_response()
}

/// `GET /api/pair-requests/{id}`: the phone checks for an answer.
async fn pair_request_status_handler(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    use crate::approval::Outcome;
    let status = match state.api.pair_requests().poll(&id) {
        Outcome::Waiting => PairRequestStatus::Waiting,
        Outcome::Approved(token) => {
            PairRequestStatus::Approved { token, server_name: state.api.inner.config.server_name.clone() }
        }
        Outcome::Denied => PairRequestStatus::Denied,
        Outcome::Gone => PairRequestStatus::Expired,
    };
    ([(header::CACHE_CONTROL, "no-store")], Json(status)).into_response()
}

/// How long browsers may keep a file of the web UI. Built assets have a
/// content hash in their name (`/assets/index-2ibwnWqT.js`), so they can be
/// kept for good; everything else (the page itself, the manifest, icons, the
/// service worker) is checked every time, so an update shows up at once.
/// Without this, browsers guess from Last-Modified and keep showing an old page
/// after an update (found in the desktop window's cache).
pub(crate) fn cache_policy(path: &str) -> &'static str {
    if path.starts_with("/assets/") { "public, max-age=31536000, immutable" } else { "no-cache" }
}

/// Adds [`cache_policy`] to responses that don't say how to cache themselves.
async fn cache_headers(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let policy = cache_policy(request.uri().path());
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(header::HeaderValue::from_static(policy));
    response
}

const UI_MISSING_PAGE: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Boom Box</title>
<style>
  :root { color-scheme: light dark; }
  body { font-family: system-ui, sans-serif; max-width: 36rem; margin: 3rem auto; padding: 0 1rem; line-height: 1.5; }
  code { font-size: 0.95em; }
</style>
</head>
<body>
<h1>Boom Box is running</h1>
<p>The web interface has not been built. Build it with <code>bun run build</code> in
<code>apps/web</code>, or start the daemon with <code>--web-dir</code> pointing at a built UI.</p>
<p>The API is available at <code>/ws</code> and <code>/api/info</code>.</p>
</body>
</html>
"#;

async fn ui_missing() -> Html<&'static str> {
    Html(UI_MISSING_PAGE)
}

/// True if `dir` holds a built UI.
pub(crate) fn has_ui(dir: Option<&Path>) -> bool {
    dir.is_some_and(|d| d.join("index.html").is_file())
}
