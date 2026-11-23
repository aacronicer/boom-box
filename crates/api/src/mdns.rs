// SPDX-License-Identifier: Apache-2.0
//! mDNS / DNS-SD advertisement of the API as `_boombox._tcp.local.`.

use std::time::Duration;

use anyhow::{Context, Result};
use boombox_core::protocol::PROTOCOL_VERSION;
use mdns_sd::{ServiceDaemon, ServiceInfo};
use tracing::{debug, info, warn};

pub(crate) const SERVICE_TYPE: &str = "_boombox._tcp.local.";

/// A registered service. Call [`Advertisement::stop`] to withdraw it.
pub(crate) struct Advertisement {
    daemon: ServiceDaemon,
    fullname: String,
}

/// `<machine-hostname>.local.`, reduced to characters valid in a DNS label.
fn local_hostname() -> String {
    let raw = hostname::get().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
    let first = raw.split('.').next().unwrap_or_default();
    let label: String = first
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
        .take(63)
        .collect();
    let label = label.trim_matches('-');
    let label = if label.is_empty() { "boombox" } else { label };
    format!("{label}.local.")
}

/// Registers the service with automatic address detection.
pub(crate) fn advertise(server_name: &str, port: u16) -> Result<Advertisement> {
    let daemon = ServiceDaemon::new().context("starting the mDNS daemon")?;
    let host = local_hostname();
    let props = [
        ("version", env!("CARGO_PKG_VERSION").to_owned()),
        ("proto", PROTOCOL_VERSION.to_string()),
    ];
    let info = ServiceInfo::new(SERVICE_TYPE, server_name, &host, (), port, &props[..])
        .context("building the mDNS service record")?
        .enable_addr_auto();
    let fullname = info.get_fullname().to_owned();
    if let Err(e) = daemon.register(info) {
        let _ = daemon.shutdown();
        return Err(e).context("registering the mDNS service");
    }
    info!(service = %fullname, %host, port, "advertising over mDNS");
    Ok(Advertisement { daemon, fullname })
}

impl Advertisement {
    /// Unregisters the service (sending goodbye packets) and stops the daemon.
    /// Blocks briefly; call it from a blocking context.
    pub(crate) fn stop(self) {
        match self.daemon.unregister(&self.fullname) {
            Ok(rx) => match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(status) => debug!(?status, "mDNS service unregistered"),
                Err(e) => warn!("mDNS unregister did not finish: {e}"),
            },
            Err(e) => warn!("mDNS unregister failed: {e}"),
        }
        match self.daemon.shutdown() {
            Ok(rx) => {
                let _ = rx.recv_timeout(Duration::from_secs(2));
            }
            Err(e) => warn!("mDNS daemon shutdown failed: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostname_is_a_local_dns_label() {
        let host = local_hostname();
        let label = host.strip_suffix(".local.").expect("ends in .local.");
        assert!(!label.is_empty() && label.len() <= 63);
        assert!(label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        assert!(!label.starts_with('-') && !label.ends_with('-'));
    }
}
