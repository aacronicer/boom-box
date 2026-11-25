// SPDX-License-Identifier: Apache-2.0
//! Pairing URLs and QR codes.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

use anyhow::{Context, Result};
use qrcode::QrCode;
use qrcode::render::{svg, unicode};

/// Everything a UI needs to show a "Connect phone" QR code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingInfo {
    /// `http://<host>:<port>/pair?code=<code>`, the QR code's content.
    pub url: String,
    /// The one-time code alone (also inside `url`).
    pub code: String,
    /// The same code as 6 digits, to type into the app instead of scanning.
    pub pin: String,
    pub expires_in_secs: u32,
    /// The QR code as a standalone SVG document (black on white).
    pub qr_svg: String,
    /// The QR code drawn with Unicode half blocks, for terminals with a dark
    /// background.
    pub qr_terminal: String,
}

/// The host phones should use to reach the server: `public_host` if set, the
/// bind address if it is a specific IP, otherwise the primary LAN IPv4.
pub(crate) fn pairing_host(public_host: Option<&str>, bind: SocketAddr) -> String {
    if let Some(host) = public_host.map(str::trim).filter(|h| !h.is_empty()) {
        return host.to_owned();
    }
    let ip = if bind.ip().is_unspecified() { primary_lan_ip() } else { bind.ip() };
    match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    }
}

/// The IPv4 address of the interface that holds the default route. Connecting
/// a UDP socket only picks a route; no packet is sent. Falls back to loopback.
pub(crate) fn primary_lan_ip() -> IpAddr {
    let detect = || -> std::io::Result<IpAddr> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
        Ok(socket.local_addr()?.ip())
    };
    match detect() {
        Ok(ip) if !ip.is_unspecified() && !ip.is_loopback() => ip,
        _ => IpAddr::V4(Ipv4Addr::LOCALHOST),
    }
}

pub(crate) fn pairing_url(host: &str, port: u16, code: &str) -> String {
    format!("http://{host}:{port}/pair?code={code}")
}

/// Renders `url` as an SVG document and as terminal text.
pub(crate) fn render_qr(url: &str) -> Result<(String, String)> {
    let code = QrCode::new(url.as_bytes()).context("encoding the pairing QR code")?;
    let svg = code
        .render::<svg::Color<'_>>()
        .min_dimensions(256, 256)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build();
    // Inverted so the code reads correctly on light-on-dark terminals.
    let terminal = code
        .render::<unicode::Dense1x2>()
        .dark_color(unicode::Dense1x2::Light)
        .light_color(unicode::Dense1x2::Dark)
        .build();
    Ok((svg, terminal))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_selection() {
        let any: SocketAddr = "0.0.0.0:8080".parse().unwrap();
        let local: SocketAddr = "127.0.0.1:8080".parse().unwrap();
        let v6: SocketAddr = "[fe80::1]:8080".parse().unwrap();
        assert_eq!(pairing_host(Some("box.example"), any), "box.example");
        assert_eq!(pairing_host(None, local), "127.0.0.1");
        assert_eq!(pairing_host(None, v6), "[fe80::1]");
        assert!(!pairing_host(None, any).is_empty());
    }

    #[test]
    fn qr_renders() {
        let (svg, term) = render_qr("http://192.168.1.2:7878/pair?code=abc").unwrap();
        assert!(svg.contains("<svg"));
        assert!(term.lines().count() > 10);
    }
}
