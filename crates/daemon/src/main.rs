// SPDX-License-Identifier: Apache-2.0
//! `boomboxd`: the Boom Box core service. Loads the OS audio backend, runs the
//! routing engine and serves the HTTP + WebSocket API that every UI talks to.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use boombox_api::{ApiConfig, ApiServer};
use boombox_core::{AudioBackend, Engine, Store};
use clap::{Parser, ValueEnum};
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
enum BackendKind {
    /// The native backend for this OS.
    #[default]
    Auto,
    /// Fake devices and streams, no audio hardware needed (UI development, demos).
    Mock,
}

/// Boom Box core service: routes each app's audio to the device you choose.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Address and port for the API (the phone needs a LAN-reachable address).
    #[arg(long, env = "BOOMBOX_BIND", default_value = "0.0.0.0:47800")]
    bind: SocketAddr,

    /// Which audio backend to use.
    #[arg(long, value_enum, default_value_t)]
    backend: BackendKind,

    /// Where the database and local token live [default: ~/.local/share/boombox].
    #[arg(long, env = "BOOMBOX_DATA_DIR")]
    data_dir: Option<PathBuf>,

    /// Built web UI to serve [default: apps/web/dist if present].
    #[arg(long, env = "BOOMBOX_WEB_DIR")]
    web_dir: Option<PathBuf>,

    /// Name shown to phones and advertised over mDNS [default: hostname].
    #[arg(long, env = "BOOMBOX_NAME")]
    name: Option<String>,

    /// Host or IP to put in pairing QR codes [default: primary LAN IPv4].
    #[arg(long, env = "BOOMBOX_PUBLIC_HOST")]
    public_host: Option<String>,

    /// Don't advertise the service over mDNS.
    #[arg(long)]
    no_mdns: bool,

    /// Print a pairing QR code for a phone at startup.
    #[arg(long)]
    pair: bool,

    /// Print a URL that opens the UI on this computer, already signed in.
    #[arg(long)]
    local_url: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let args = Args::parse();

    let data_dir = match &args.data_dir {
        Some(d) => d.clone(),
        None => dirs::data_dir().context("no data directory; pass --data-dir")?.join("boombox"),
    };
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("creating data directory {}", data_dir.display()))?;

    // The mock backend gets its own database so fake devices never mix with real ones.
    let db_name = if args.backend == BackendKind::Mock { "boombox-mock.db" } else { "boombox.db" };
    let db_path = data_dir.join(db_name);
    let store = Arc::new(
        Store::open(&db_path).with_context(|| format!("opening database {}", db_path.display()))?,
    );
    info!(path = %db_path.display(), "database open");

    let backend = load_backend(args.backend).await?;
    info!(backend = backend.name(), "audio backend loaded");
    let engine = Engine::start(backend, store.clone()).await.context("starting routing engine")?;

    let server_name = args.name.clone().unwrap_or_else(default_server_name);
    let web_dir = args.web_dir.clone().or_else(find_web_dir);
    match &web_dir {
        Some(d) => info!(path = %d.display(), "serving web UI"),
        None => warn!("web UI not found; build it with `bun run build` in apps/web or pass --web-dir"),
    }

    let api = ApiServer::new(
        engine,
        store,
        ApiConfig {
            bind: args.bind,
            web_dir,
            server_name: server_name.clone(),
            mdns: !args.no_mdns,
            data_dir: data_dir.clone(),
            public_host: args.public_host.clone(),
        },
    );
    let local_token = api.ensure_local_token().context("creating the local token")?;
    let bound = api.bind().await.with_context(|| format!("binding {}", args.bind))?;
    let port = bound.local_addr().port();
    info!(%server_name, addr = %bound.local_addr(), "Boom Box core listening");

    if args.local_url {
        println!("\nOpen Boom Box on this computer:\n  http://127.0.0.1:{port}/#token={local_token}\n");
    }
    if args.pair {
        let pairing = api.create_pairing(port).context("creating a pairing code")?;
        println!(
            "\nScan with your phone to pair (expires in {} min):\n{}\n  {}\n",
            pairing.expires_in_secs / 60,
            pairing.qr_terminal,
            pairing.url
        );
    }

    bound.run(shutdown_signal()).await?;
    info!("Boom Box core stopped");
    Ok(())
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

#[cfg(not(all(target_os = "linux", feature = "pipewire")))]
async fn native_backend() -> Result<Arc<dyn AudioBackend>> {
    anyhow::bail!(
        "this build has no native audio backend for {}; use --backend mock",
        std::env::consts::OS
    )
}

fn default_server_name() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Boom Box".to_owned())
}

/// `apps/web/dist` next to the current directory or the executable's repo checkout.
fn find_web_dir() -> Option<PathBuf> {
    let mut candidates = vec![PathBuf::from("apps/web/dist")];
    if let Ok(exe) = std::env::current_exe() {
        // target/{debug,release}/boomboxd -> repo root
        if let Some(root) = exe.parent().and_then(Path::parent).and_then(Path::parent) {
            candidates.push(root.join("apps/web/dist"));
        }
    }
    candidates.into_iter().find(|p| p.join("index.html").is_file())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
    info!("shutting down");
}
