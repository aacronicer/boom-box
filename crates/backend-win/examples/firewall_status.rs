// SPDX-License-Identifier: Apache-2.0
//! Read-only: what Boom Box's pairing sheet would say about the firewall.
//! `cargo run -p boombox-backend-win --example firewall_status -- 47800`

#[cfg(windows)]
fn main() {
    use boombox_core::network::Firewall;
    tracing_subscriber::fmt().with_env_filter("boombox_backend_win=debug").init();
    let port = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(47800);
    let fw = boombox_backend_win::firewall::WindowsFirewall::new();
    let t = std::time::Instant::now();
    let status = fw.status(port, std::net::Ipv4Addr::UNSPECIFIED.into());
    println!("port {port}: {status:?} (for {:?}, {:?})", std::env::current_exe().unwrap(), t.elapsed());
}

#[cfg(not(windows))]
fn main() {}
