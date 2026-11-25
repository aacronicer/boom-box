// SPDX-License-Identifier: Apache-2.0
//! [`LinuxFirewall`]: lets phones reach the core through ufw or firewalld.
//!
//! - **firewalld** (Fedora, openSUSE): its D-Bus API answers queries without
//!   admin rights, so we know for sure whether the port is open (Fedora
//!   Workstation's default zone already allows 1025–65535).
//! - **ufw** (Ubuntu family): rules are only readable by root, so we can only
//!   tell that it is on; the API layer remembers when we opened it.
//!
//! Opening runs the firewall's own CLI through `pkexec`, so the desktop shows
//! the system's password prompt; the rule covers only the core's TCP port and
//! only the local network the computer is on.

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use boombox_core::network::{Firewall, FirewallError, FirewallKind, FirewallStatus};
use tracing::{debug, warn};

/// Comment on the rule so people know what it is in `ufw status`.
const RULE_COMMENT: &str = "Boom Box phone remote";

#[derive(Debug, Default)]
pub struct LinuxFirewall;

impl LinuxFirewall {
    pub fn new() -> Self {
        Self
    }
}

/// Exit code and stdout, or `None` if the program couldn't run.
fn run(program: &Path, args: &[&str]) -> Option<(i32, String)> {
    let out = Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    Some((out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// Finds a program in PATH or the sbin directories (often not in a user's PATH).
fn find(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(["/usr/sbin", "/sbin", "/usr/bin", "/bin"].map(PathBuf::from))
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

fn service_active(unit: &str) -> bool {
    find("systemctl").and_then(|s| run(&s, &["is-active", "--quiet", unit])).is_some_and(|(code, _)| code == 0)
}

/// `ENABLED=yes` in ufw.conf: ufw filters traffic (its systemd unit is
/// "active" even when ufw itself is disabled).
pub fn ufw_enabled(conf: &str) -> bool {
    conf.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .any(|(k, v)| k.trim() == "ENABLED" && v.trim().trim_matches('"').eq_ignore_ascii_case("yes"))
}

/// Whether a firewalld port list (`80/tcp 1025-65535/tcp 5353/udp`) covers `port`/tcp.
pub fn firewalld_ports_allow(list: &str, port: u16) -> bool {
    list.split_whitespace().filter_map(|p| p.strip_suffix("/tcp")).any(|range| match range.split_once('-') {
        Some((lo, hi)) => matches!((lo.parse::<u16>(), hi.parse::<u16>()), (Ok(lo), Ok(hi)) if (lo..=hi).contains(&port)),
        None => range.parse::<u16>() == Ok(port),
    })
}

/// Whether firewalld rich rules (one per line) accept `port`/tcp.
pub fn firewalld_rich_rules_allow(rules: &str, port: u16) -> bool {
    let needle = format!("port=\"{port}\"");
    rules.lines().any(|r| r.contains(&needle) && r.contains("protocol=\"tcp\"") && r.trim_end().ends_with("accept"))
}

/// The IPv4 network `ip` belongs to, from `ip -o -4 addr show` output
/// (`2: wlp0s20f3    inet 172.20.10.2/28 brd …`): `172.20.10.0/28`.
pub fn ipv4_network(ip_addr_output: &str, ip: Ipv4Addr) -> Option<String> {
    ip_addr_output.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        words.find(|w| *w == "inet")?;
        let (addr, prefix) = words.next()?.split_once('/')?;
        if addr.parse::<Ipv4Addr>().ok()? != ip {
            return None;
        }
        let prefix: u32 = prefix.parse().ok().filter(|p| *p <= 32)?;
        let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
        Some(format!("{}/{prefix}", Ipv4Addr::from(u32::from(ip) & mask)))
    })
}

/// The firewalld rich rule that lets `network` reach `port`/tcp.
pub fn firewalld_rule(network: &str, port: u16) -> String {
    format!("rule family=\"ipv4\" source address=\"{network}\" port port=\"{port}\" protocol=\"tcp\" accept")
}

fn local_network(ip: IpAddr) -> Result<String, FirewallError> {
    let IpAddr::V4(v4) = ip else {
        return Err(FirewallError::Failed("Only IPv4 networks are supported for now.".into()));
    };
    let ip_cmd = find("ip").ok_or_else(|| FirewallError::Failed("The `ip` command is missing.".into()))?;
    let (_, out) = run(&ip_cmd, &["-o", "-4", "addr", "show"])
        .ok_or_else(|| FirewallError::Failed("Couldn't read this computer's network.".into()))?;
    ipv4_network(&out, v4).ok_or_else(|| FirewallError::Failed(format!("Couldn't find the network for {ip}.")))
}

/// Runs an admin command through pkexec (the desktop's password prompt).
fn pkexec(args: &[&str], manual: &str) -> Result<(), FirewallError> {
    let pkexec = find("pkexec").ok_or_else(|| FirewallError::Failed(format!("No password prompt available. In a terminal, run: {manual}")))?;
    let status = Command::new(pkexec)
        .args(args)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| FirewallError::Failed(format!("Couldn't ask for permission ({e}). In a terminal, run: {manual}")))?;
    match status.code() {
        Some(0) => Ok(()),
        // 126: the prompt was dismissed or permission denied.
        Some(126) => Err(FirewallError::Cancelled),
        // 127: no authentication agent (e.g. a headless session).
        _ => Err(FirewallError::Failed(format!("Couldn't change the firewall. In a terminal, run: {manual}"))),
    }
}

impl Firewall for LinuxFirewall {
    fn status(&self, port: u16, _lan_ip: IpAddr) -> Option<FirewallStatus> {
        if service_active("firewalld") {
            let phones_allowed = find("firewall-cmd").and_then(|fw| {
                let (code, zone) = run(&fw, &["--get-default-zone"])?;
                let zone = zone.trim();
                if code != 0 || zone.is_empty() {
                    return None;
                }
                let zone_arg = format!("--zone={zone}");
                let (_, ports) = run(&fw, &[&zone_arg, "--list-ports"])?;
                let (_, rules) = run(&fw, &[&zone_arg, "--list-rich-rules"])?;
                Some(firewalld_ports_allow(&ports, port) || firewalld_rich_rules_allow(&rules, port))
            });
            debug!(?phones_allowed, "firewalld is active");
            return Some(FirewallStatus { kind: FirewallKind::Firewalld, phones_allowed });
        }
        let ufw_on = std::fs::read_to_string("/etc/ufw/ufw.conf").is_ok_and(|c| ufw_enabled(&c));
        if ufw_on && service_active("ufw") {
            debug!("ufw is enabled");
            return Some(FirewallStatus { kind: FirewallKind::Ufw, phones_allowed: None });
        }
        None
    }

    fn allow_phones(&self, port: u16, lan_ip: IpAddr) -> Result<String, FirewallError> {
        let network = local_network(lan_ip)?;
        let port_s = port.to_string();
        let status = self.status(port, lan_ip);
        match status.map(|s| s.kind) {
            Some(FirewallKind::Firewalld) => {
                let fw = find("firewall-cmd").ok_or_else(|| FirewallError::Failed("firewall-cmd is missing.".into()))?;
                let (_, zone) = run(&fw, &["--get-default-zone"]).unwrap_or_default();
                let zone = zone.trim().to_owned();
                let rule = firewalld_rule(&network, port);
                let manual = format!("sudo firewall-cmd --permanent --zone={zone} --add-rich-rule='{rule}' && sudo firewall-cmd --reload");
                // One prompt for both steps; zone and rule are passed as
                // arguments, never spliced into the script.
                let fw_path = fw.to_string_lossy().into_owned();
                let script = "\"$1\" --permanent --zone=\"$2\" --add-rich-rule=\"$3\" && \"$1\" --reload";
                pkexec(&["/bin/sh", "-c", script, "sh", &fw_path, &zone, &rule], &manual)?;
            }
            Some(FirewallKind::Ufw) => {
                let ufw = find("ufw").ok_or_else(|| FirewallError::Failed("ufw is missing.".into()))?;
                let manual = format!("sudo ufw allow from {network} to any port {port} proto tcp");
                let ufw = ufw.to_string_lossy().into_owned();
                pkexec(
                    &[&ufw, "allow", "from", &network, "to", "any", "port", &port_s, "proto", "tcp", "comment", RULE_COMMENT],
                    &manual,
                )?;
            }
            Some(FirewallKind::Windows) | None => {
                warn!("asked to open a firewall, but none is active");
                return Ok(network);
            }
        }
        Ok(network)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ufw_conf_switch() {
        assert!(!ufw_enabled("# comment\nENABLED=no\nLOGLEVEL=low\n"));
        assert!(ufw_enabled("ENABLED=yes\n"));
        assert!(ufw_enabled("  ENABLED = \"yes\"\n"));
        assert!(!ufw_enabled("#ENABLED=yes\n"));
    }

    #[test]
    fn firewalld_ports_and_ranges() {
        // Fedora Workstation's default zone.
        assert!(firewalld_ports_allow("1025-65535/udp 1025-65535/tcp", 47800));
        assert!(!firewalld_ports_allow("1025-65535/udp", 47800));
        assert!(firewalld_ports_allow("22/tcp 47800/tcp", 47800));
        assert!(!firewalld_ports_allow("22/tcp 4780/tcp", 47800));
        assert!(!firewalld_ports_allow("", 47800));
    }

    #[test]
    fn firewalld_rich_rules() {
        let ours = firewalld_rule("192.168.1.0/24", 47800);
        assert!(firewalld_rich_rules_allow(&format!("{ours}\n"), 47800));
        assert!(!firewalld_rich_rules_allow(&ours, 8080));
        assert!(!firewalld_rich_rules_allow("rule family=\"ipv4\" port port=\"47800\" protocol=\"tcp\" reject", 47800));
    }

    #[test]
    fn network_of_an_address() {
        // As on the dev machine (an iPhone hotspot), plus a usual home network.
        let out = "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever\n\
                   2: wlp0s20f3    inet 172.20.10.2/28 brd 172.20.10.15 scope global dynamic wlp0s20f3\n\
                   3: enp3s0    inet 192.168.1.40/24 brd 192.168.1.255 scope global enp3s0\n";
        assert_eq!(ipv4_network(out, "172.20.10.2".parse().unwrap()).as_deref(), Some("172.20.10.0/28"));
        assert_eq!(ipv4_network(out, "192.168.1.40".parse().unwrap()).as_deref(), Some("192.168.1.0/24"));
        assert_eq!(ipv4_network(out, "10.0.0.5".parse().unwrap()), None);
    }
}
