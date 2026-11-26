// SPDX-License-Identifier: Apache-2.0
//! The Boom Box core service as a library: loads the OS audio backend, runs the
//! routing engine and serves the HTTP + WebSocket API.
//!
//! Used by the `boomboxd` command-line daemon and embedded by the desktop app
//! (`apps/desktop`), so both start the core the same way.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use boombox_api::{ApiConfig, ApiServer, PairingInfo};
use boombox_core::{AudioBackend, Engine, Store};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tracing::{info, warn};

/// Default API port.
pub const DEFAULT_PORT: u16 = 47800;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum BackendKind {
    /// The native backend for this OS.
    #[default]
    Auto,
    /// Fake devices and streams, no audio hardware needed (UI development, demos).
    Mock,
}

/// How to start the core.
#[derive(Debug, Clone)]
pub struct CoreOptions {
    pub bind: SocketAddr,
    pub backend: BackendKind,
    /// Database and local token location. `None` = [`default_data_dir`].
    pub data_dir: Option<PathBuf>,
    /// Built web UI. `None` = look for `apps/web/dist`.
    pub web_dir: Option<PathBuf>,
    /// Shown to phones and over mDNS. `None` = hostname.
    pub name: Option<String>,
    pub public_host: Option<String>,
    pub mdns: bool,
}

impl Default for CoreOptions {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from(([0, 0, 0, 0], DEFAULT_PORT)),
            backend: BackendKind::Auto,
            data_dir: None,
            web_dir: None,
            name: None,
            public_host: None,
            mdns: true,
        }
    }
}

/// A running core. Dropping it does not stop the server; call [`shutdown`](Self::shutdown).
pub struct RunningCore {
    api: ApiServer,
    engine: Engine,
    addr: SocketAddr,
    local_token: String,
    server_name: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<Result<()>>>,
}

impl RunningCore {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    /// URL that opens the UI on this computer, already signed in.
    pub fn local_url(&self) -> String {
        local_url(self.port(), &self.local_token)
    }

    /// A fresh one-time pairing code + QR for a phone.
    pub fn create_pairing(&self) -> Result<PairingInfo> {
        self.api.create_pairing(self.port())
    }

    /// Stops the server (WebSocket clients get a close frame) and waits for it.
    pub async fn shutdown(&mut self) -> Result<()> {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        let stopped: Result<()> = match self.task.take() {
            Some(task) => match tokio::time::timeout(Duration::from_secs(5), task).await {
                Ok(joined) => joined.context("API server task panicked")?,
                Err(_) => {
                    warn!("API server did not stop within 5 s");
                    Ok(())
                }
            },
            None => Ok(()),
        };
        stopped?;
        // Last: the backend gives back what it borrowed (WirePlumber settings on Linux).
        self.engine.shutdown().await;
        Ok(())
    }

    /// Resolves when the server stops on its own (e.g. a fatal error).
    pub async fn wait(&mut self) -> Result<()> {
        match self.task.take() {
            Some(task) => task.await.context("API server task panicked")?,
            None => Ok(()),
        }
    }
}

pub fn local_url(port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}/#token={token}")
}

/// `~/.local/share/boombox` (or the OS equivalent).
pub fn default_data_dir() -> Result<PathBuf> {
    Ok(dirs::data_dir().context("no data directory; pass --data-dir")?.join("boombox"))
}

/// True if starting failed because the port is already taken (usually another
/// Boom Box core is running).
pub fn is_addr_in_use(err: &anyhow::Error) -> bool {
    err.chain().any(|c| {
        c.downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse)
    })
}

/// Reads the local token another running core wrote to `data_dir`.
pub fn read_local_token(data_dir: &Path) -> Option<String> {
    std::fs::read_to_string(data_dir.join("local-token"))
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

/// Starts backend, engine and API server. Returns once the port is bound.
pub async fn start(opts: CoreOptions) -> Result<RunningCore> {
    // Fail fast, before opening PipeWire, if another core already holds the port.
    // (The real bind happens below; the window between them is harmless.)
    drop(
        std::net::TcpListener::bind(opts.bind)
            .with_context(|| format!("binding {}", opts.bind))?,
    );

    let data_dir = match &opts.data_dir {
        Some(d) => d.clone(),
        None => default_data_dir()?,
    };
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("creating data directory {}", data_dir.display()))?;

    // The mock backend gets its own database so fake devices never mix with real ones.
    let db_name = if opts.backend == BackendKind::Mock { "boombox-mock.db" } else { "boombox.db" };
    let db_path = data_dir.join(db_name);
    let store = Arc::new(
        Store::open(&db_path).with_context(|| format!("opening database {}", db_path.display()))?,
    );
    info!(path = %db_path.display(), "database open");

    let server_name = opts.name.clone().unwrap_or_else(default_server_name);
    let web_dir = opts.web_dir.clone().or_else(find_web_dir);
    match &web_dir {
        Some(d) => info!(path = %d.display(), "serving web UI"),
        None => warn!("web UI not found; build it with `bun run build` in apps/web or pass --web-dir"),
    }

    let backend = load_backend(opts.backend).await?;
    info!(backend = backend.name(), "audio backend loaded");
    let engine = Engine::start(backend, store.clone()).await.context("starting routing engine")?;

    let api = ApiServer::new(
        engine.clone(),
        store,
        ApiConfig {
            bind: opts.bind,
            web_dir,
            server_name: server_name.clone(),
            mdns: opts.mdns,
            data_dir: data_dir.clone(),
            public_host: opts.public_host.clone(),
        },
    );
    // Lets the pairing dialog spot a firewall that blocks phones, and open it.
    #[cfg(target_os = "linux")]
    let api = api.with_firewall(std::sync::Arc::new(boombox_backend_linux::firewall::LinuxFirewall::new()));
    #[cfg(windows)]
    let api = api.with_firewall(std::sync::Arc::new(boombox_backend_win::firewall::WindowsFirewall::new()));
    let local_token = api.ensure_local_token().context("creating the local token")?;
    let bound = api.bind().await?;
    let addr = bound.local_addr();
    info!(%server_name, %addr, "Boom Box core listening");

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let task = tokio::spawn(bound.run(async move {
        let _ = shutdown_rx.await;
    }));

    Ok(RunningCore {
        engine,
        api,
        addr,
        local_token,
        server_name,
        shutdown_tx: Some(shutdown_tx),
        task: Some(task),
    })
}

async fn load_backend(kind: BackendKind) -> Result<Arc<dyn AudioBackend>> {
    match kind {
        BackendKind::Mock => Ok(Arc::new(boombox_core::mock::MockBackend::demo())),
        BackendKind::Auto => native_backend().await,
    }
}

#[cfg(all(target_os = "linux", feature = "pipewire"))]
async fn native_backend() -> Result<Arc<dyn AudioBackend>> {
    let backend = boombox_backend_linux::PipeWireBackend::start()
        .await
        .context("connecting to PipeWire (is the PipeWire daemon running?)")?;
    Ok(backend)
}

#[cfg(windows)]
async fn native_backend() -> Result<Arc<dyn AudioBackend>> {
    let backend = boombox_backend_win::WindowsBackend::start().await.context("opening Windows audio")?;
    Ok(backend)
}

#[cfg(not(any(windows, all(target_os = "linux", feature = "pipewire"))))]
async fn native_backend() -> Result<Arc<dyn AudioBackend>> {
    anyhow::bail!(
        "this build has no native audio backend for {}; use --backend mock",
        std::env::consts::OS
    )
}

fn default_server_name() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .or_else(|| hostname::get().ok().map(|h| h.to_string_lossy().into_owned()))
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Boom Box".to_owned())
}

/// Finds the built web UI: next to the executable (headless tarball), in a
/// system install, or in a repo checkout during development.
pub fn find_web_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("web")); // boomboxd-<ver>-<arch>/web
            candidates.push(dir.join("../share/boombox/web")); // <prefix>/bin + <prefix>/share
        }
        // target/{debug,release}/<bin> -> repo root
        if let Some(root) = exe.parent().and_then(Path::parent).and_then(Path::parent) {
            candidates.push(root.join("apps/web/dist"));
        }
    }
    candidates.push(PathBuf::from("/usr/share/boombox/web"));
    candidates.push(PathBuf::from("/usr/lib/Boom Box/web")); // the desktop app's packages
    candidates.push(PathBuf::from("apps/web/dist"));
    candidates.into_iter().find(|p| p.join("index.html").is_file())
}
