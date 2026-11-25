// SPDX-License-Identifier: Apache-2.0
//! `boomboxd`: run the Boom Box core from a terminal. The desktop app embeds the
//! same core (see the library in `lib.rs`).

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result};
use boomboxd::{BackendKind, CoreOptions};
use clap::Parser;
use tracing::info;
use tracing_subscriber::EnvFilter;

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

    let mut core = boomboxd::start(CoreOptions {
        bind: args.bind,
        backend: args.backend,
        data_dir: args.data_dir,
        web_dir: args.web_dir,
        name: args.name,
        public_host: args.public_host,
        mdns: !args.no_mdns,
    })
    .await
    .map_err(|e| {
        if boomboxd::is_addr_in_use(&e) {
            e.context("the port is taken; is Boom Box already running (desktop app or another boomboxd)?")
        } else {
            e
        }
    })?;

    if args.local_url {
        println!("\nOpen Boom Box on this computer:\n  {}\n", core.local_url());
    }
    if args.pair {
        let pairing = core.create_pairing().context("creating a pairing code")?;
        println!(
            "\nScan with your phone to pair (expires in {} min):\n{}\n  {}\n\nOr type this code in the Boom Box app: {} {}\n",
            pairing.expires_in_secs / 60,
            pairing.qr_terminal,
            pairing.url,
            &pairing.pin[..3],
            &pairing.pin[3..]
        );
    }

    tokio::select! {
        result = core.wait() => return result,
        () = shutdown_signal() => {}
    }
    core.shutdown().await?;
    info!("Boom Box core stopped");
    Ok(())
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
