// SPDX-License-Identifier: Apache-2.0
//! Test harness: a real API server on 127.0.0.1:0 over the mock backend, a raw
//! HTTP/1.1 client and WebSocket helpers.

#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use boombox_api::{ApiConfig, ApiServer};
use boombox_core::mock::{MockBackend, device, media};
use boombox_core::model::DeviceKind;
use boombox_core::protocol::Event;
use boombox_core::{Engine, Store};
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub const SPEAKERS: &str = "alsa_output.speakers";
pub const JBL: &str = "bluez_output.jbl";
const WAIT: Duration = Duration::from_secs(5);

/// A temporary directory removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir()
            .join(format!("boombox-api-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Harness {
    pub api: ApiServer,
    pub addr: SocketAddr,
    pub backend: Arc<MockBackend>,
    pub store: Arc<Store>,
    pub data_dir: TempDir,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<anyhow::Result<()>>>,
}

#[derive(Default)]
pub struct Options {
    pub web_dir: Option<PathBuf>,
    pub pairing_ttl: Option<Duration>,
    pub mdns: bool,
    /// Address put in pairing links instead of the bind IP.
    pub public_host: Option<String>,
    pub firewall: Option<Arc<dyn boombox_core::network::Firewall>>,
}

pub async fn start() -> Harness {
    start_with(Options::default()).await
}

pub async fn start_with(opts: Options) -> Harness {
    let backend = MockBackend::new();
    let mut speakers = device(SPEAKERS, "Speakers", DeviceKind::Wired);
    speakers.is_default = true;
    backend.add_device(speakers);
    backend.add_device(device(JBL, "JBL", DeviceKind::Bluetooth));
    backend.add_stream("spotify", "Spotify", Some(media("Midnight City", "M83", true)));
    let backend = Arc::new(backend);

    let store = Arc::new(Store::open_in_memory().unwrap());
    let engine = Engine::start(backend.clone(), store.clone()).await.unwrap();
    let data_dir = TempDir::new("data");
    let config = ApiConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        web_dir: opts.web_dir,
        server_name: "Test Box".into(),
        mdns: opts.mdns,
        data_dir: data_dir.path().join("state"),
        public_host: opts.public_host,
    };
    let mut api = ApiServer::new(engine, store.clone(), config);
    if let Some(fw) = opts.firewall {
        api = api.with_firewall(fw);
    }
    if let Some(ttl) = opts.pairing_ttl {
        api = api.with_pairing_ttl(ttl);
    }
    let bound = api.bind().await.unwrap();
    let addr = bound.local_addr();
    let (stop, stopped) = oneshot::channel::<()>();
    let task = tokio::spawn(bound.run(async move {
        let _ = stopped.await;
    }));
    Harness { api, addr, backend, store, data_dir, stop: Some(stop), task: Some(task) }
}

impl Harness {
    /// Triggers shutdown and waits for `run` to return.
    pub async fn shutdown(&mut self) -> anyhow::Result<()> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let task = self.task.take().expect("already shut down");
        tokio::time::timeout(WAIT, task).await.expect("server did not stop").unwrap()
    }

    /// Pairs a new client over HTTP and returns its token.
    pub async fn pair(&self, name: &str) -> String {
        let pairing = self.api.create_pairing(self.addr.port()).unwrap();
        let body = serde_json::json!({ "code": pairing.code, "name": name }).to_string();
        let resp = http(self.addr, "POST", "/pair", Some(&body)).await;
        assert_eq!(resp.status, 200, "pairing failed: {}", resp.body);
        resp.json()["token"].as_str().unwrap().to_owned()
    }

    /// Pairs, connects and authenticates; consumes welcome + snapshot.
    pub async fn client(&self, name: &str) -> (Ws, boombox_core::protocol::Snapshot) {
        let token = self.pair(name).await;
        let mut ws = connect(self.addr).await;
        send_json(&mut ws, serde_json::json!({ "type": "auth", "token": token })).await;
        match recv_event(&mut ws).await {
            Some(Event::Welcome { .. }) => {}
            other => panic!("expected welcome, got {other:?}"),
        }
        match recv_event(&mut ws).await {
            Some(Event::Snapshot(s)) => (ws, s),
            other => panic!("expected snapshot, got {other:?}"),
        }
    }
}

pub struct HttpResponse {
    pub status: u16,
    pub headers: String,
    pub body: String,
}

impl HttpResponse {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.body))
    }

    pub fn header(&self, name: &str) -> Option<String> {
        self.headers.lines().find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
        })
    }
}

/// Minimal HTTP/1.1 client: one request per connection.
pub async fn http(addr: SocketAddr, method: &str, path: &str, body: Option<&str>) -> HttpResponse {
    http_raw(addr, method, path, body.map(str::as_bytes)).await
}

pub async fn http_raw(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
) -> HttpResponse {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    if let Some(body) = body {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    if let Some(body) = body {
        // The server may answer (413) and close before reading everything.
        let _ = stream.write_all(body).await;
    }
    let mut raw = Vec::new();
    let _ = tokio::time::timeout(WAIT, stream.read_to_end(&mut raw)).await.expect("http timeout");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    HttpResponse { status, headers: head.to_owned(), body: body.to_owned() }
}

pub async fn connect(addr: SocketAddr) -> Ws {
    let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
    ws
}

pub async fn send_json(ws: &mut Ws, value: serde_json::Value) {
    send_text(ws, &value.to_string()).await;
}

pub async fn send_text(ws: &mut Ws, text: &str) {
    ws.send(Message::text(text.to_owned())).await.unwrap();
}

/// What came out of the socket next.
#[derive(Debug)]
pub enum Received {
    Event(Event),
    Closed(Option<CloseFrame>),
}

pub async fn recv(ws: &mut Ws) -> Received {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(text))) => {
                    let event = serde_json::from_str(text.as_str())
                        .unwrap_or_else(|e| panic!("bad event ({e}): {text}"));
                    return Received::Event(event);
                }
                Some(Ok(Message::Close(frame))) => return Received::Closed(frame),
                Some(Ok(_)) => continue,
                Some(Err(_)) | None => return Received::Closed(None),
            }
        }
    })
    .await
    .expect("timed out waiting for a websocket message")
}

/// The next event, or `None` if the socket closed.
pub async fn recv_event(ws: &mut Ws) -> Option<Event> {
    match recv(ws).await {
        Received::Event(e) => Some(e),
        Received::Closed(_) => None,
    }
}

/// Skips events until one matches.
pub async fn recv_until(ws: &mut Ws, pred: impl Fn(&Event) -> bool) -> Event {
    loop {
        match recv_event(ws).await {
            Some(e) if pred(&e) => return e,
            Some(_) => continue,
            None => panic!("socket closed while waiting for an event"),
        }
    }
}

/// Reads until the socket closes and returns the close code, if any.
pub async fn expect_closed(ws: &mut Ws) -> Option<u16> {
    loop {
        match recv(ws).await {
            Received::Event(_) => continue,
            Received::Closed(frame) => return frame.map(|f| u16::from(f.code)),
        }
    }
}
