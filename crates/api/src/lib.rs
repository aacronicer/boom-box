// SPDX-License-Identifier: Apache-2.0
//! Boom Box API server: HTTP + WebSocket on one port, phone pairing with QR
//! codes, and mDNS discovery.
//!
//! Routes:
//! - `GET /ws`: the client WebSocket (see [`boombox_core::protocol`]). The first
//!   message must be `auth {token}` within 5 seconds. A rejected socket gets an
//!   `error` event and is closed with [`CLOSE_UNAUTHORIZED`] (4401) or
//!   [`CLOSE_AUTH_TIMEOUT`] (4408).
//! - `POST /pair` with `{code, name}`: swaps a one-time pairing code for a
//!   long-lived token, answering `{token, server_name}`; 400 for a malformed
//!   body, 401 for an unknown, used or expired code.
//! - `GET /api/info`: `{server_name, protocol_version}`, no auth.
//! - Everything else: the built web UI from `web_dir`, with SPA fallback to
//!   `index.html` (so `GET /pair?code=…` opens the app), or a short "UI not
//!   built" page when there is none.

mod approval;
mod auth;
mod http;
mod mdns;
mod pairing;
mod ws;

use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use boombox_core::network::{Firewall, FirewallError, FirewallStatus};
use boombox_core::{Engine, Store};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};

pub use auth::hash_secret;
pub use pairing::PairingInfo;
pub use ws::{CLOSE_AUTH_TIMEOUT, CLOSE_UNAUTHORIZED};

use auth::PairingCodes;

/// Longest [`BoundServer::run`] waits for WebSocket sessions to close.
const SESSION_DRAIN_TIMEOUT: Duration = Duration::from_secs(3);

/// How the API server is set up.
#[derive(Debug, Clone)]
pub struct ApiConfig {
    /// Address to listen on; port 0 picks a free port.
    pub bind: SocketAddr,
    /// Directory with the built web UI (`index.html` + assets).
    pub web_dir: Option<PathBuf>,
    /// Name shown to clients and advertised over mDNS.
    pub server_name: String,
    /// Advertise `_boombox._tcp.local.` over mDNS.
    pub mdns: bool,
    /// Where the local token file lives.
    pub data_dir: PathBuf,
    /// Host name or IP to put in pairing URLs instead of the detected LAN IP.
    pub public_host: Option<String>,
}

pub(crate) struct Inner {
    pub(crate) engine: Engine,
    pub(crate) store: Arc<Store>,
    pub(crate) config: ApiConfig,
    pairing: Mutex<PairingCodes>,
    pub(crate) pair_requests: Mutex<approval::PairRequests>,
    local_token: Mutex<()>,
    /// Port of the last successful [`ApiServer::bind`], 0 before that.
    bound_port: AtomicU16,
    /// This OS's firewall, if the daemon knows how to talk to it.
    firewall: OnceLock<Arc<dyn Firewall>>,
}

/// Settings key: the LAN IP the firewall was opened for (ufw can't be asked).
const FIREWALL_ALLOWED_IP: &str = "firewall.allowed_ip";

/// Cheap-to-clone handle to the API server.
#[derive(Clone)]
pub struct ApiServer {
    pub(crate) inner: Arc<Inner>,
}

impl ApiServer {
    pub fn new(engine: Engine, store: Arc<Store>, config: ApiConfig) -> Self {
        Self {
            inner: Arc::new(Inner {
                engine,
                store,
                config,
                pairing: Mutex::new(PairingCodes::new(auth::PAIRING_TTL)),
                pair_requests: Mutex::new(approval::PairRequests::default()),
                local_token: Mutex::new(()),
                bound_port: AtomicU16::new(0),
                firewall: OnceLock::new(),
            }),
        }
    }

    /// Lets the server check and open this OS's firewall for phones.
    pub fn with_firewall(self, firewall: Arc<dyn Firewall>) -> Self {
        let _ = self.inner.firewall.set(firewall);
        self
    }

    /// This computer's address on the local network, as phones see it;
    /// `None` when it has none (only loopback), so phones can't connect.
    pub(crate) fn lan_ip(&self) -> Option<IpAddr> {
        let config = &self.inner.config;
        let host = pairing::pairing_host(config.public_host.as_deref(), config.bind);
        match host.parse::<IpAddr>() {
            Ok(ip) if ip.is_loopback() || ip.is_unspecified() => None,
            Ok(ip) => Some(ip),
            // A host name (`--public-host`): phones use that; the firewall
            // still guards the LAN address.
            Err(_) => Some(pairing::primary_lan_ip()).filter(|ip| !ip.is_loopback()),
        }
    }

    /// Whether phones can reach this computer: on a network at all, and what
    /// the firewall does. Runs firewall commands off the async workers.
    pub(crate) async fn network_status(&self) -> (bool, Option<FirewallStatus>) {
        let Some(ip) = self.lan_ip() else { return (false, None) };
        let port = self.inner.bound_port.load(Ordering::Relaxed);
        let Some(fw) = self.inner.firewall.get().cloned() else { return (true, None) };
        let status = tokio::task::spawn_blocking(move || fw.status(port, ip)).await.ok().flatten();
        let status = status.map(|mut s| {
            // ufw can't be asked without admin rights; remember what we opened.
            if s.phones_allowed.is_none() {
                let remembered = self.inner.store.setting(FIREWALL_ALLOWED_IP).ok().flatten();
                if remembered.as_deref() == Some(ip.to_string().as_str()) {
                    s.phones_allowed = Some(true);
                }
            }
            s
        });
        (true, status)
    }

    pub(crate) fn pair_requests(&self) -> MutexGuard<'_, approval::PairRequests> {
        self.inner.pair_requests.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Registers a new paired client and returns its token.
    pub(crate) async fn add_client(&self, name: &str) -> Result<String> {
        let token = auth::new_token()?;
        let store = self.inner.store.clone();
        let (hash, name) = (auth::hash_secret(&token), name.to_owned());
        tokio::task::spawn_blocking(move || store.add_client(&hash, &name)).await??;
        Ok(token)
    }

    /// Answers a pairing request: approving mints the phone's token.
    pub(crate) async fn answer_pair_request(&self, id: &str, allow: bool) -> Result<(), String> {
        let name = self.pair_requests().waiting_name(id).map_err(|e| e.to_string())?;
        let token = if allow {
            Some(self.add_client(&name).await.map_err(|e| {
                warn!("saving a paired client failed: {e:#}");
                "Couldn't save the pairing.".to_owned()
            })?)
        } else {
            None
        };
        self.pair_requests().answer(id, token).map_err(|e| e.to_string())?;
        use boombox_core::protocol::Event;
        self.inner.engine.announce(Event::PairRequestClosed { id: id.to_owned() });
        if allow {
            info!(client = %name, "pairing request approved");
            self.inner.engine.announce(Event::ClientPaired { name });
        } else {
            info!(client = %name, "pairing request refused");
        }
        Ok(())
    }

    /// Opens the firewall to phones on the local network (the OS asks the
    /// user). Returns the network opened, e.g. `192.168.1.0/24`.
    pub(crate) async fn allow_phones(&self) -> Result<String, FirewallError> {
        let ip = self
            .lan_ip()
            .ok_or_else(|| FirewallError::Failed("This computer isn't connected to a network.".into()))?;
        let fw = self
            .inner
            .firewall
            .get()
            .cloned()
            .ok_or_else(|| FirewallError::Failed("Boom Box can't change this system's firewall.".into()))?;
        let port = self.inner.bound_port.load(Ordering::Relaxed);
        let opened = tokio::task::spawn_blocking(move || fw.allow_phones(port, ip))
            .await
            .map_err(|e| FirewallError::Failed(e.to_string()))??;
        if let Err(e) = self.inner.store.set_setting(FIREWALL_ALLOWED_IP, Some(&ip.to_string())) {
            warn!("remembering the firewall rule failed: {e}");
        }
        info!(network = %opened, port, "firewall opened to phones");
        Ok(opened)
    }

    /// Changes how long new pairing codes stay valid (default 5 minutes).
    /// Mainly for tests.
    pub fn with_pairing_ttl(self, ttl: Duration) -> Self {
        self.pairing_codes().set_ttl(ttl);
        self
    }

    pub fn config(&self) -> &ApiConfig {
        &self.inner.config
    }

    pub(crate) fn pairing_codes(&self) -> MutexGuard<'_, PairingCodes> {
        self.inner.pairing.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Binds the TCP listener. Port 0 picks a free port; see
    /// [`BoundServer::local_addr`].
    pub async fn bind(&self) -> Result<BoundServer> {
        let listener = TcpListener::bind(self.inner.config.bind)
            .await
            .with_context(|| format!("binding {}", self.inner.config.bind))?;
        let addr = listener.local_addr()?;
        self.inner.bound_port.store(addr.port(), Ordering::Relaxed);
        Ok(BoundServer { api: self.clone(), listener, addr })
    }

    /// Creates a one-time pairing code and its QR code. `port` is the port
    /// phones should connect to, normally `BoundServer::local_addr().port()`.
    /// The URL host is `public_host`, else the bind IP if it is not a wildcard,
    /// else the primary LAN IPv4. Codes expire after 5 minutes and work once;
    /// at most 16 are outstanding (the oldest is dropped).
    pub fn create_pairing(&self, port: u16) -> Result<PairingInfo> {
        let (new, ttl) = {
            let mut codes = self.pairing_codes();
            (codes.create()?, codes.ttl())
        };
        let (code, pin) = (new.code, new.pin);
        let config = &self.inner.config;
        let host = pairing::pairing_host(config.public_host.as_deref(), config.bind);
        let url = pairing::pairing_url(&host, port, &code);
        let (qr_svg, qr_terminal) = pairing::render_qr(&url)?;
        Ok(PairingInfo {
            url,
            code,
            pin,
            expires_in_secs: u32::try_from(ttl.as_secs()).unwrap_or(u32::MAX),
            qr_svg,
            qr_terminal,
        })
    }

    /// [`create_pairing`](Self::create_pairing) with the port from the last
    /// [`bind`](Self::bind). Used for the `create_pairing` WebSocket command.
    pub(crate) fn create_pairing_for_bound_port(&self) -> Result<PairingInfo> {
        match self.inner.bound_port.load(Ordering::Relaxed) {
            0 => Err(anyhow!("the API server is not listening yet")),
            port => self.create_pairing(port),
        }
    }

    /// The desktop window's credential, kept in `data_dir/local-token`
    /// (mode 0600). Returns the stored token if it belongs to a known client,
    /// otherwise registers a new one as "This computer" and writes it.
    pub fn ensure_local_token(&self) -> Result<String> {
        let _guard = self.inner.local_token.lock().unwrap_or_else(|e| e.into_inner());
        auth::ensure_local_token(&self.inner.store, &self.inner.config.data_dir)
    }
}

/// A listening server, ready to [`run`](BoundServer::run).
pub struct BoundServer {
    api: ApiServer,
    listener: TcpListener,
    addr: SocketAddr,
}

impl BoundServer {
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Serves until `shutdown` resolves. Starts the mDNS advertisement if
    /// enabled and not bound to loopback (a failure there is only logged),
    /// and on shutdown closes every WebSocket session and withdraws the
    /// advertisement.
    pub async fn run(self, shutdown: impl Future<Output = ()> + Send + 'static) -> Result<()> {
        let BoundServer { api, listener, addr } = self;
        let config = &api.inner.config;
        if !http::has_ui(config.web_dir.as_deref()) {
            debug!("no built web UI found; serving a placeholder page");
        }

        let advertisement = if config.mdns && addr.ip().is_loopback() {
            info!("not advertising over mDNS: listening on loopback only");
            None
        } else if config.mdns {
            let name = config.server_name.clone();
            let port = addr.port();
            match tokio::task::spawn_blocking(move || mdns::advertise(&name, port)).await {
                Ok(Ok(ad)) => Some(ad),
                Ok(Err(e)) => {
                    warn!("mDNS advertisement unavailable: {e:#}");
                    None
                }
                Err(e) => {
                    warn!("mDNS advertisement task failed: {e}");
                    None
                }
            }
        } else {
            None
        };

        let (stop_tx, stop_rx) = watch::channel(false);
        // Every WebSocket session holds a clone of `sessions_tx`; once all are
        // dropped, `sessions_rx.recv()` returns `None`.
        let (sessions_tx, mut sessions_rx) = mpsc::channel::<()>(1);
        let app = http::router(api.clone(), stop_rx, sessions_tx);
        info!(%addr, "API server listening");
        let served = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(async move {
                shutdown.await;
                let _ = stop_tx.send(true);
            })
            .await;

        // Upgraded WebSocket connections are not covered by axum's graceful
        // shutdown; give sessions a moment to send their close frames so the
        // caller can exit right after `run` returns.
        if tokio::time::timeout(SESSION_DRAIN_TIMEOUT, sessions_rx.recv()).await.is_err() {
            debug!("some WebSocket sessions did not close in time");
        }

        if let Some(ad) = advertisement {
            let _ = tokio::task::spawn_blocking(move || ad.stop()).await;
        }
        served.context("API server failed")
    }
}
