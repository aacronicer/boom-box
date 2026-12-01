// SPDX-License-Identifier: Apache-2.0
//! Boom Box desktop app.
//!
//! Runs the Boom Box core in-process (routing engine, OS audio backend, API
//! server for the phone) and shows the shared web UI in a window. Closing the
//! window keeps the core running in the tray; "Quit" stops everything.
//!
//! The window is just another client: it loads the UI from the core's own
//! server (`http://127.0.0.1:<port>/`) and talks to it over the WebSocket, like
//! the phone does. It has no Tauri IPC access.
//!
//! If another core already runs (e.g. `boomboxd` in a terminal), the app
//! attaches to it instead of starting a second one.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Context, Result};
use boomboxd::{CoreOptions, RunningCore};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

const MAIN_WINDOW: &str = "main";

/// The only outside pages Boom Box links to (the "Built by" tag): they open
/// in the system browser, never inside the app window.
const OWNER: &str = "aacronicer";

/// The window's HTTP caches (WebKitGTK on Linux, WebView2 on Windows), under
/// the app's local data folder. Saved settings live elsewhere and are kept.
const WEB_CACHES: &[&str] = &["WebKitCache", "EBWebView/Default/Cache", "EBWebView/Default/Code Cache"];

/// Versions before 0.10.1 served the UI without cache headers, and the window
/// kept showing a cached old page after an update. Empty the window's HTTP
/// cache once whenever the app's version changes.
fn clear_web_cache_after_update(app: &AppHandle) {
    let Ok(dir) = app.path().app_local_data_dir() else { return };
    let marker = dir.join("web-cache-version");
    let version = app.package_info().version.to_string();
    if std::fs::read_to_string(&marker).is_ok_and(|v| v.trim() == version) {
        return;
    }
    for cache in WEB_CACHES {
        let path = dir.join(cache);
        if path.exists() {
            match std::fs::remove_dir_all(&path) {
                Ok(()) => info!(path = %path.display(), "cleared the window's cache after an update"),
                Err(e) => warn!(path = %path.display(), "could not clear the window's cache: {e}"),
            }
        }
    }
    let _ = std::fs::create_dir_all(&dir);
    if let Err(e) = std::fs::write(&marker, &version) {
        warn!("could not record the cache version: {e}");
    }
}

/// `https://github.com/aacronicer` or a page under it.
fn is_allowed_link(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("github.com")
        && url.path().trim_end_matches('/').split('/').nth(1) == Some(OWNER)
}

/// Opens an allowed link in the user's browser.
fn open_in_browser(url: &Url) {
    #[cfg(target_os = "linux")]
    let opened = std::process::Command::new("xdg-open").arg(url.as_str()).spawn();
    #[cfg(target_os = "windows")]
    let opened = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url.as_str()]).spawn();
    #[cfg(target_os = "macos")]
    let opened = std::process::Command::new("open").arg(url.as_str()).spawn();
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    let opened: std::io::Result<std::process::Child> = Err(std::io::ErrorKind::Unsupported.into());
    if let Err(e) = opened {
        warn!(%url, "could not open the browser: {e}");
    }
}
/// Passed by the autostart entry: start in the tray without opening the window.
const HIDDEN_ARG: &str = "--hidden";

struct AppState {
    /// Signed-in URL of the UI (`http://127.0.0.1:<port>/#token=…`).
    url: Url,
    /// `None` when attached to a core started elsewhere.
    core: Mutex<Option<RunningCore>>,
}

/// Undoes environment leaked by a snap-packaged parent (e.g. VS Code's terminal):
/// its GTK/GIO module paths and GSettings schemas don't match the system
/// WebKitGTK, which then crashes (missing schema keys, wrong libpthread).
#[cfg(target_os = "linux")]
fn scrub_snap_environment() {
    let Some(snap) = std::env::var_os("SNAP") else { return };
    let inside_snap = std::env::current_exe().is_ok_and(|exe| exe.starts_with(&snap));
    if inside_snap {
        return;
    }
    const LEAKED: &[&str] = &[
        "GTK_PATH",
        "GTK_EXE_PREFIX",
        "GTK_IM_MODULE_FILE",
        "GIO_MODULE_DIR",
        "GSETTINGS_SCHEMA_DIR",
        "GDK_PIXBUF_MODULE_FILE",
        "GDK_PIXBUF_MODULEDIR",
        "LOCPATH",
    ];
    // SAFETY: called first thing in `main`, before any other thread exists.
    unsafe {
        for key in LEAKED {
            std::env::remove_var(key);
        }
        // VS Code keeps the pre-snap values as `<NAME>_VSCODE_SNAP_ORIG`.
        for (key, value) in std::env::vars_os() {
            if let Some(name) = key.to_str().and_then(|k| k.strip_suffix("_VSCODE_SNAP_ORIG")) {
                if value.is_empty() {
                    std::env::remove_var(name);
                } else {
                    std::env::set_var(name, &value);
                }
            }
        }
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    scrub_snap_environment();

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let app = tauri::Builder::default()
        // A second launch (app menu, autostart, double click) focuses this one.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app, false)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![HIDDEN_ARG])))
        .setup(|app| {
            clear_web_cache_after_update(app.handle());
            let start_hidden = std::env::args().any(|a| a == HIDDEN_ARG);
            let web_dir = bundled_web_dir(app.handle());
            match tauri::async_runtime::block_on(start_or_attach(web_dir)) {
                Ok((url, core)) => {
                    app.manage(AppState { url, core: Mutex::new(core) });
                    build_tray(app.handle())?;
                    if !start_hidden {
                        show_main(app.handle(), false);
                    }
                }
                Err(e) => {
                    error!("could not start Boom Box: {e:#}");
                    show_error(app.handle(), &e);
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window hides it; the core keeps running in the tray.
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == MAIN_WINDOW
                && window.app_handle().try_state::<AppState>().is_some()
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("failed to build the Boom Box app");

    app.run(|app, event| match event {
        // Keep running in the tray when no window is open, unless Quit asked
        // for an exit (`code` is set) or startup failed (no state).
        RunEvent::ExitRequested { api, code: None, .. } if app.try_state::<AppState>().is_some() => {
            api.prevent_exit();
        }
        RunEvent::Exit => stop_core(app),
        _ => {}
    });
}

/// The web UI bundled with the app (also served to phones), if present.
/// Falls back to the repo's `apps/web/dist` during development.
fn bundled_web_dir(app: &AppHandle) -> Option<PathBuf> {
    let bundled = app.path().resource_dir().ok().map(|d| d.join("web"));
    bundled
        .filter(|d| d.join("index.html").is_file())
        .or_else(boomboxd::find_web_dir)
}

/// Core options, overridable with the same environment variables as
/// `boomboxd` (`BOOMBOX_BIND`, `BOOMBOX_DATA_DIR`), e.g. to test a build on a
/// spare port next to an installed copy.
fn core_options(web_dir: Option<PathBuf>) -> Result<CoreOptions> {
    let mut options = CoreOptions { web_dir, ..CoreOptions::default() };
    if let Ok(bind) = std::env::var("BOOMBOX_BIND") {
        options.bind = bind.parse().with_context(|| format!("BOOMBOX_BIND={bind} is not ip:port"))?;
    }
    if let Some(dir) = std::env::var_os("BOOMBOX_DATA_DIR") {
        options.data_dir = Some(PathBuf::from(dir));
    }
    Ok(options)
}

/// Starts the core, or attaches to one that already holds the port.
async fn start_or_attach(web_dir: Option<PathBuf>) -> Result<(Url, Option<RunningCore>)> {
    let options = core_options(web_dir)?;
    let port = options.bind.port();
    let data_dir = match &options.data_dir {
        Some(d) => d.clone(),
        None => boomboxd::default_data_dir()?,
    };
    match boomboxd::start(options).await {
        Ok(core) => {
            info!(addr = %core.addr(), "Boom Box core started");
            let url = Url::parse(&core.local_url()).context("bad local URL")?;
            Ok((url, Some(core)))
        }
        Err(e) if boomboxd::is_addr_in_use(&e) => {
            let token = boomboxd::read_local_token(&data_dir).with_context(|| {
                format!("port {port} is in use by another program, not Boom Box")
            })?;
            warn!("a Boom Box core is already running; this window will use it");
            let url = Url::parse(&boomboxd::local_url(port, &token)).context("bad local URL")?;
            Ok((url, None))
        }
        Err(e) => Err(e),
    }
}

fn stop_core(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else { return };
    let core = state.core.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(mut core) = core {
        info!("stopping Boom Box core");
        if let Err(e) = tauri::async_runtime::block_on(core.shutdown()) {
            warn!("core shutdown: {e:#}");
        }
    }
}

/// Shows (creating if needed) and focuses the main window. With `pair`, opens
/// the "Connect phone" QR sheet.
fn show_main(app: &AppHandle, pair: bool) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        if pair {
            let _ = window.eval("window.location.hash = 'pair'");
        }
        return;
    }
    let Some(state) = app.try_state::<AppState>() else { return };
    let mut url = state.url.clone();
    if pair {
        let fragment = url.fragment().map(|f| format!("{f}&pair")).unwrap_or_else(|| "pair".into());
        url.set_fragment(Some(&fragment));
    }
    let origin = state.url.origin();
    let built = WebviewWindowBuilder::new(app, MAIN_WINDOW, WebviewUrl::External(url))
        .title("Boom Box")
        .inner_size(1120.0, 760.0)
        .min_inner_size(380.0, 560.0)
        .center()
        // Stay on the core's own pages. The few allowed outside links open
        // in the system browser; anything else opens nowhere.
        .on_navigation(move |target| {
            let allowed = target.origin() == origin;
            if !allowed {
                if is_allowed_link(target) {
                    open_in_browser(target);
                } else {
                    warn!(url = %target, "blocked navigation away from Boom Box");
                }
            }
            allowed
        })
        .on_new_window(|target, _features| {
            if is_allowed_link(&target) {
                open_in_browser(&target);
            } else {
                warn!(url = %target, "blocked a new window");
            }
            tauri::webview::NewWindowResponse::Deny
        })
        .build();
    match built {
        Ok(window) => {
            let _ = window.set_focus();
        }
        Err(e) => error!("could not open the window: {e}"),
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Boom Box", true, None::<&str>)?;
    let pair = MenuItem::with_id(app, "pair", "Connect phone…", true, None::<&str>)?;
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
    let autostart =
        CheckMenuItem::with_id(app, "autostart", "Start with computer", true, autostart_on, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Boom Box", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &pair,
            &PredefinedMenuItem::separator(app)?,
            &autostart,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Boom Box")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "open" => show_main(app, false),
            "pair" => show_main(app, true),
            "autostart" => {
                let launcher = app.autolaunch();
                let enable = !launcher.is_enabled().unwrap_or(false);
                let result = if enable { launcher.enable() } else { launcher.disable() };
                if let Err(e) = result {
                    warn!("could not change start-with-computer: {e}");
                }
                let _ = autostart.set_checked(launcher.is_enabled().unwrap_or(false));
            }
            "quit" => app.exit(0),
            _ => {}
        })
        // Windows/macOS: a left click opens the window. (Linux trays only show the menu.)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle(), false);
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

#[cfg(target_os = "linux")]
const AUDIO_HINT: &str = "Check that PipeWire is running, then open Boom Box again.";
#[cfg(windows)]
const AUDIO_HINT: &str = "Check that Windows Audio is running (Settings → System → Sound), then open Boom Box again.";
#[cfg(not(any(target_os = "linux", windows)))]
const AUDIO_HINT: &str = "Open Boom Box again.";

/// Startup failed: show what went wrong in a small window. Closing it quits.
fn show_error(app: &AppHandle, err: &anyhow::Error) {
    let message = html_escape(&format!("{err:#}"));
    let html = format!(
        "<!doctype html><meta charset=utf-8><title>Boom Box</title>\
         <body style=\"font:15px system-ui,sans-serif;margin:32px;background:#0d0d12;color:#eee\">\
         <h2 style=\"color:#ff8a5e;margin-top:0\">Boom Box could not start</h2>\
         <p style=\"line-height:1.5\">{message}</p>\
         <p style=\"color:#999\">{AUDIO_HINT}</p></body>"
    );
    let url = match Url::parse(&format!("data:text/html;charset=utf-8,{}", percent_encode(&html))) {
        Ok(u) => u,
        Err(_) => return,
    };
    if let Err(e) = WebviewWindowBuilder::new(app, "error", WebviewUrl::External(url))
        .title("Boom Box")
        .inner_size(520.0, 300.0)
        .center()
        .build()
    {
        error!("could not show the error window: {e}");
        app.exit(1);
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owners_github_opens_outside() {
        let ok = |u: &str| is_allowed_link(&Url::parse(u).unwrap());
        assert!(ok("https://github.com/aacronicer"));
        assert!(ok("https://github.com/aacronicer/"));
        assert!(ok("https://github.com/aacronicer/boom-box"));
        assert!(!ok("https://github.com/aacronicerX"));
        assert!(!ok("http://github.com/aacronicer"));
        assert!(!ok("https://github.com.evil.example/aacronicer"));
        assert!(!ok("https://example.com/aacronicer"));
        assert!(!ok("file:///etc/passwd"));
    }
}
