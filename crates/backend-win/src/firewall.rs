// SPDX-License-Identifier: Apache-2.0
//! [`WindowsFirewall`]: lets phones reach the core through Windows Defender
//! Firewall.
//!
//! - **Status** reads the firewall over COM (`INetFwPolicy2`), no admin rights
//!   needed: is it on for the network profiles in use, and do its inbound
//!   rules let TCP to the core's port through? A block rule for the program
//!   wins; Windows makes one when someone answers *Cancel* to its "allow this
//!   app?" prompt the first time the core listens.
//! - **Allowing** runs `netsh` elevated (one UAC prompt): it removes Boom Box's
//!   old rules (including such a block rule for this program) and adds one
//!   rule for the core's TCP port, from the local subnet only, on the network
//!   profiles in use.

use std::net::IpAddr;

use boombox_core::network::{Firewall, FirewallError, FirewallKind, FirewallStatus};
use tracing::{debug, warn};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0};
use windows::Win32::NetworkManagement::WindowsFirewall::{
    INetFwPolicy2, INetFwRule, INetFwRule3, NET_FW_ACTION_ALLOW, NET_FW_ACTION_BLOCK, NET_FW_PROFILE_TYPE2, NET_FW_RULE_DIR_IN,
    NetFwPolicy2,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::System::Variant::{VARIANT, VT_DISPATCH};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, Interface, PCWSTR, w};

/// The rule's name in *Windows Defender Firewall with Advanced Security*.
pub const RULE_NAME: &str = "Boom Box phone remote";

const PROFILE_DOMAIN: i32 = 1;
const PROFILE_PRIVATE: i32 = 2;
const PROFILE_PUBLIC: i32 = 4;
const PROTOCOL_TCP: i32 = 6;
const PROTOCOL_ANY: i32 = 256;

#[derive(Debug, Default)]
pub struct WindowsFirewall;

impl WindowsFirewall {
    pub fn new() -> Self {
        Self
    }
}

/// Does a rule's `LocalPorts` (`*`, `47800`, `80,443`, `1025-65535`, empty)
/// cover `port`?
pub fn ports_cover(list: &str, port: u16) -> bool {
    let list = list.trim();
    if list.is_empty() || list == "*" {
        return true;
    }
    list.split(',').map(str::trim).any(|p| match p.split_once('-') {
        Some((lo, hi)) => matches!((lo.trim().parse::<u16>(), hi.trim().parse::<u16>()), (Ok(lo), Ok(hi)) if (lo..=hi).contains(&port)),
        None => p.parse::<u16>() == Ok(port),
    })
}

/// Expands `%VAR%` in a rule's program path, the way Windows stores them.
fn expand_env(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                out.push_str(&std::env::var(name).unwrap_or_else(|_| format!("%{name}%")));
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Is a rule's program (empty: any program) this executable?
pub fn program_matches(rule_program: &str, exe: &str) -> bool {
    let p = rule_program.trim();
    p.is_empty() || expand_env(p).eq_ignore_ascii_case(exe)
}

/// One inbound rule, reduced to what decides whether phones get through.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub name: String,
    pub allow: bool,
    pub profiles: i32,
    pub protocol: i32,
    pub ports: String,
    pub program: String,
}

/// Phones allowed? A matching block rule wins over allow rules; with none,
/// the profile's default inbound action decides.
pub fn decide(rules: &[Rule], profiles: i32, port: u16, exe: &str, default_allows: bool) -> bool {
    let applies = |r: &&Rule| {
        r.profiles & profiles != 0
            && (r.protocol == PROTOCOL_TCP || r.protocol == PROTOCOL_ANY)
            && ports_cover(&r.ports, port)
            && program_matches(&r.program, exe)
    };
    let matching: Vec<&Rule> = rules.iter().filter(applies).collect();
    if let Some(r) = matching.iter().find(|r| !r.allow) {
        debug!(rule = %r.name, "phones blocked by");
        return false;
    }
    if let Some(r) = matching.iter().find(|r| r.allow) {
        debug!(rule = %r.name, "phones allowed by");
        return true;
    }
    default_allows
}

/// `netsh` profile list for a profile mask: `private,public`.
pub fn profile_names(mask: i32) -> String {
    let mut names = Vec::new();
    if mask & PROFILE_DOMAIN != 0 {
        names.push("domain");
    }
    if mask & PROFILE_PRIVATE != 0 {
        names.push("private");
    }
    if mask & PROFILE_PUBLIC != 0 {
        names.push("public");
    }
    if names.is_empty() {
        names.push("private");
    }
    names.join(",")
}

/// The elevated command: drop our old rules, add the new one.
pub fn allow_command(port: u16, exe: &str, profiles: i32) -> String {
    format!(
        "netsh advfirewall firewall delete rule name=\"{RULE_NAME}\" & \
         netsh advfirewall firewall delete rule name=all dir=in program=\"{exe}\" & \
         netsh advfirewall firewall add rule name=\"{RULE_NAME}\" dir=in action=allow protocol=TCP \
         localport={port} remoteip=localsubnet profile={profiles} program=\"{exe}\"",
        profiles = profile_names(profiles)
    )
}

struct Com(bool);

impl Com {
    fn init() -> Self {
        // SAFETY: balanced in Drop when it succeeded (also S_FALSE).
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: undoes our CoInitializeEx.
            unsafe { CoUninitialize() };
        }
    }
}

fn exe_path() -> Option<String> {
    std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned())
}

/// Firewall on for the profiles in use: the profile mask and default action.
fn read(port: u16, exe: &str) -> windows::core::Result<Option<bool>> {
    // SAFETY: plain COM reads; COM is initialised by the caller.
    unsafe {
        let policy: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER)?;
        let current = policy.CurrentProfileTypes()?;
        let mut on = 0;
        let mut default_allows = false;
        for bit in [PROFILE_DOMAIN, PROFILE_PRIVATE, PROFILE_PUBLIC] {
            if current & bit != 0 && policy.get_FirewallEnabled(NET_FW_PROFILE_TYPE2(bit))?.as_bool() {
                on |= bit;
                default_allows |= policy.get_DefaultInboundAction(NET_FW_PROFILE_TYPE2(bit))? == NET_FW_ACTION_ALLOW;
            }
        }
        if on == 0 {
            return Ok(None);
        }
        let mut rules = Vec::new();
        let list: IEnumVARIANT = policy.Rules()?._NewEnum()?.cast()?;
        loop {
            let mut v = [VARIANT::default()];
            let mut fetched = 0u32;
            let _ = list.Next(&mut v, &mut fetched);
            if fetched == 0 {
                break;
            }
            let inner = &v[0].Anonymous.Anonymous;
            if inner.vt != VT_DISPATCH {
                continue;
            }
            let Some(dispatch) = (*inner.Anonymous.pdispVal).clone() else { continue };
            let Ok(rule) = dispatch.cast::<INetFwRule>() else { continue };
            if !rule.Enabled().is_ok_and(|e| e.as_bool()) || rule.Direction().ok() != Some(NET_FW_RULE_DIR_IN) {
                continue;
            }
            let action = rule.Action()?;
            if action != NET_FW_ACTION_ALLOW && action != NET_FW_ACTION_BLOCK {
                continue;
            }
            // Rules for one Store app (package), one Windows service or one
            // account's processes look like "any program" here but only cover
            // that app, service or account.
            let rule3 = rule.cast::<INetFwRule3>().ok();
            let set = |v: Option<windows::core::BSTR>| v.is_some_and(|s| !s.is_empty() && s != "*");
            if set(rule3.as_ref().and_then(|r| r.LocalAppPackageId().ok()))
                || set(rule3.as_ref().and_then(|r| r.LocalUserOwner().ok()))
                || set(rule3.as_ref().and_then(|r| r.LocalUserAuthorizedList().ok()))
                || set(rule.ServiceName().ok())
            {
                continue;
            }
            rules.push(Rule {
                name: rule.Name().map(|b| b.to_string()).unwrap_or_default(),
                allow: action == NET_FW_ACTION_ALLOW,
                profiles: rule.Profiles().unwrap_or(0),
                protocol: rule.Protocol().unwrap_or(PROTOCOL_ANY),
                ports: rule.LocalPorts().map(|b| b.to_string()).unwrap_or_default(),
                program: rule.ApplicationName().map(|b| b.to_string()).unwrap_or_default(),
            });
        }
        debug!(rules = rules.len(), profiles = on, "firewall rules read");
        Ok(Some(decide(&rules, on, port, exe, default_allows)))
    }
}

fn current_profiles() -> i32 {
    // SAFETY: plain COM read; COM is initialised by the caller.
    unsafe {
        CoCreateInstance::<_, INetFwPolicy2>(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER)
            .and_then(|p| p.CurrentProfileTypes())
            .unwrap_or(PROFILE_PRIVATE)
    }
}

/// Runs `cmd /c <command>` elevated (UAC prompt) and waits for it.
fn run_elevated(command: &str) -> Result<u32, FirewallError> {
    let params = HSTRING::from(format!("/s /c \"{command}\""));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: w!("cmd.exe"),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` and the strings it points to outlive the call; we own
    // and close the process handle.
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut info) {
            return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
                FirewallError::Cancelled
            } else {
                FirewallError::Failed(format!("Windows could not ask for permission: {}", e.message()))
            });
        }
        if info.hProcess.is_invalid() {
            return Err(FirewallError::Failed("Windows did not run the firewall command.".into()));
        }
        let waited = WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1u32;
        let got = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        if waited != WAIT_OBJECT_0 || got.is_err() {
            return Err(FirewallError::Failed("The firewall command did not finish.".into()));
        }
        Ok(code)
    }
}

impl Firewall for WindowsFirewall {
    fn status(&self, port: u16, _lan_ip: IpAddr) -> Option<FirewallStatus> {
        let _com = Com::init();
        let exe = exe_path()?;
        match read(port, &exe) {
            Ok(None) => None,
            Ok(Some(allowed)) => Some(FirewallStatus { kind: FirewallKind::Windows, phones_allowed: Some(allowed) }),
            Err(e) => {
                warn!("cannot read the Windows firewall: {e}");
                Some(FirewallStatus { kind: FirewallKind::Windows, phones_allowed: None })
            }
        }
    }

    fn allow_phones(&self, port: u16, _lan_ip: IpAddr) -> Result<String, FirewallError> {
        let _com = Com::init();
        let exe = exe_path().ok_or_else(|| FirewallError::Failed("Boom Box cannot find its own program file.".into()))?;
        let code = run_elevated(&allow_command(port, &exe, current_profiles()))?;
        if code != 0 {
            return Err(FirewallError::Failed(format!("Windows Firewall refused the rule (netsh exit code {code}).")));
        }
        Ok("the local network".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Program Files\Boom Box\boombox.exe";

    fn rule(allow: bool, profiles: i32, ports: &str, program: &str) -> Rule {
        Rule { name: String::new(), allow, profiles, protocol: PROTOCOL_TCP, ports: ports.into(), program: program.into() }
    }

    #[test]
    fn port_lists() {
        assert!(ports_cover("*", 47800));
        assert!(ports_cover("", 47800));
        assert!(ports_cover("47800", 47800));
        assert!(ports_cover("80, 47800", 47800));
        assert!(ports_cover("1025-65535", 47800));
        assert!(!ports_cover("80,443", 47800));
        assert!(!ports_cover("RPC", 47800));
    }

    #[test]
    fn programs() {
        assert!(program_matches("", EXE));
        assert!(program_matches(r"c:\program files\boom box\BOOMBOX.EXE", EXE));
        assert!(!program_matches(r"C:\Windows\explorer.exe", EXE));
    }

    #[test]
    fn decisions() {
        let p = PROFILE_PRIVATE;
        assert!(!decide(&[], p, 47800, EXE, false), "default block, no rule");
        assert!(decide(&[], p, 47800, EXE, true), "default allow");
        assert!(decide(&[rule(true, p, "47800", "")], p, 47800, EXE, false));
        assert!(decide(&[rule(true, p, "*", EXE)], p, 47800, EXE, false), "the prompt's program rule");
        assert!(!decide(&[rule(true, PROFILE_PUBLIC, "47800", "")], p, 47800, EXE, false), "other profile");
        assert!(
            !decide(&[rule(true, p, "47800", ""), rule(false, p, "*", EXE)], p, 47800, EXE, false),
            "a block rule for the program wins"
        );
        let mut udp = rule(true, p, "47800", "");
        udp.protocol = 17;
        assert!(!decide(&[udp], p, 47800, EXE, false), "UDP doesn't count");
    }

    #[test]
    fn command() {
        let c = allow_command(47800, EXE, PROFILE_PRIVATE | PROFILE_PUBLIC);
        assert!(c.contains("localport=47800 remoteip=localsubnet profile=private,public"));
        assert!(c.contains(&format!("program=\"{EXE}\"")));
        assert_eq!(profile_names(0), "private");
    }
}
