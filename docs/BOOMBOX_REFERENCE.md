# Boom Box — Development Reference

As of 2026-11-26 · Owner: Aacronicer

> Source of truth for building Boom Box. Keep this file in the repo (`docs/BOOMBOX_REFERENCE.md`) and tick the **Progress tracker** as features land.
> Visual flowchart: [Boom Box — How the App Works](https://claude.ai/artifact/J45dF1wkYDG9KLjFGzF5jU) · Editable doc: [Boom Box — Development Reference](https://claude.ai/artifact/NBzCTA6pKsXcS162aK5Wjs)

## Overview

Boom Box is an open-source, cross-platform app that sends each media stream to the output device you choose, all controlled from one place: the PC or your phone.

- **Problem:** phones and PCs mix every app into one stream and send it to one "default" device. You can't play Spotify on a Bluetooth speaker, a movie on wired headphones and a game on a second headset at the same time without fighting the OS.
- **Goal:** one control point (desktop window or phone remote) where every playing app and every connected device shows up as a card, and you drag a stream onto a device to route it. Like Spotify Connect, but for any app.
- **Gap it fills:** existing tools are single-platform (SonicRoute, EarTrumpet on Windows, audiolane on macOS, Helvum on Linux) or pro audio graphs (Splitwave). None is a simple, cross-platform, phone-controllable stream-to-device manager.
- **Name:** Boom Box (earlier working names Audio Router and Patchwire were dropped; Patchwire is an existing Linux project).
- **License:** Apache 2.0.

## How audio works today

The hardware already supports many outputs at once; the bottleneck is the OS audio server in the middle, which merges every app into one mix for one default device.

1. **Apps** (Spotify, a browser, a game) just say "play this sound". They don't choose a device.
2. **OS audio server** mixes and routes. This is where Boom Box works: WASAPI on Windows, CoreAudio on macOS, PipeWire on Linux, AudioFlinger on Android.
3. **Device drivers** feed Bluetooth (A2DP), wired jacks and USB DACs. If three devices are connected, the OS can see all three.

| OS | Per-app routing support | What Boom Box must do |
| --- | --- | --- |
| Linux (PipeWire) | Full, per stream | Relink stream nodes to sinks. Easiest. |
| Windows | Partial, per app | Set each app's output via the undocumented audio policy interface (as EarTrumpet does). |
| macOS | None native | Capture each app's audio (ScreenCaptureKit) and replay it to the chosen device. Hardest; adds latency. |
| Android / iOS | Almost none | Out of scope for routing. The phone is the remote (and later an output). |

Bluetooth limits: every OS can connect several A2DP speakers to one adapter, but they share the adapter's airtime, and on most laptops (e.g. Intel AX201) Bluetooth also shares its antenna with Wi-Fi. Two speakers on SBC/AAC usually work; high-bitrate codecs or heavy Wi-Fi traffic cause stutter. A second USB Bluetooth adapter is a separate radio and removes the limit; a USB DAC or Wi-Fi speakers add outputs without radio load. Bluetooth headphones also add 150–300 ms of internal delay that many (e.g. the dev machine's Boult Airbass) don't report, so groups mixing them with wired outputs drift by that amount; per-device delay calibration is a possible later feature (decided 2026-11-24: not a priority, it's a device limitation).

## Features

The MVP is per-app routing plus a phone remote; everything else builds on that core.

| Feature | What it does | Release |
| --- | --- | --- |
| Device discovery | Lists every output (Bluetooth, wired, USB) with live hotplug | MVP |
| Stream discovery | Shows which apps are playing, with title, artwork and play state from OS media sessions | MVP |
| Per-app routing | Drag a stream onto a device; independent volume per route | MVP |
| Multi-device playback | Play one app on several devices at once, kept in sync (Linux: PipeWire combine-stream with latency compensation; Windows: Boom Box captures the app and plays copies itself). Losing one device keeps the others playing | MVP |
| Network speakers | AirPlay speakers on the LAN appear as devices (Linux: PipeWire raop-discover loaded in the core's process); Snapcast/tunnel/RTP sinks are recognised as network devices | MVP |
| Wireless health hints | Warn when several Bluetooth devices share one adapter (radio) or a slow Wi-Fi speaker holds a group back | MVP |
| Saved routes | A route auto-applies next time the app plays and the device is connected | MVP |
| Phone remote (PWA) | Same cards on the phone, paired by QR code, live over WebSocket | MVP |
| Media control | Play, pause, next on any app through OS media sessions | MVP |
| Fallback and restore | A device drops: its streams move to a fallback; it reconnects: they move back | MVP |
| Built-in player | Play a file or URL (yt-dlp) straight to a chosen device via mpv | v1 |
| Profiles | Save a whole setup ("Movie night") and apply it in one tap | v1 |
| Native mobile app | Background discovery, lock-screen controls, widgets | v2 |
| Phone as speaker | Stream audio to the phone over Wi-Fi so it becomes another output | v2 |
| Remote access | Control from outside the home network via a relay | v2 |

## Architecture

One Rust core owns all routing state; every UI is a client, and each OS is a pluggable backend.

```
 ┌────────────────┐   ┌────────────────┐   ┌────────────────────┐
 │ Desktop window │   │  Phone remote  │   │ Native mobile app  │
 │ Tauri 2 shell  │   │ PWA (by core)  │   │ v2: Expo / RN      │
 └───────┬────────┘   └───────┬────────┘   └─────────┬──────────┘
         │   JSON over WebSocket (paired token)      │
 ┌───────▼────────────────────▼──────────────────────▼──────────┐
 │                 Boom Box core (Rust daemon)                   │
 │  ┌────────────┐ ┌────────────────┐ ┌──────────┐ ┌──────────┐ │
 │  │ API server │ │ ROUTING ENGINE │ │ Local DB │ │  Player  │ │
 │  │ axum + WS  │ │ routes, volume │ │ routes,  │ │ mpv +    │ │
 │  │ mDNS, QR   │ │ fallback       │ │ profiles │ │ yt-dlp   │ │
 │  └────────────┘ └────────────────┘ └──────────┘ └──────────┘ │
 │  ┌──────────────────────────────────────────────────────────┐ │
 │  │ AudioBackend trait: devices, streams, route, volume,     │ │
 │  │ events                                                   │ │
 │  └──────────────────────────────────────────────────────────┘ │
 └───────┬────────────────────┬──────────────────────┬──────────┘
 ┌───────▼────────┐   ┌───────▼────────┐   ┌─────────▼──────────┐
 │ Linux backend  │   │Windows backend │   │  macOS backend     │
 │ PipeWire+MPRIS │   │WASAPI, policy, │   │ CoreAudio +        │
 │                │   │SMTC            │   │ ScreenCaptureKit   │
 └───────┬────────┘   └───────┬────────┘   └─────────┬──────────┘
 ┌───────▼────────────────────▼──────────────────────▼──────────┐
 │   OS audio server → Bluetooth, wired and USB outputs          │
 └───────────────────────────────────────────────────────────────┘
```

Clients never call the OS directly. Each backend implements the same `AudioBackend` trait, so supporting a new OS means adding one crate.

**Desktop app.** The Tauri app (`apps/desktop`) runs the core in its own process via `boomboxd::start` and opens a window on `http://127.0.0.1:47800/`, the same UI the phone gets. The window has no Tauri IPC; it is a WebSocket client like any other. Closing the window hides it to the tray (menu: Open, Connect phone…, Start with computer, Quit). A second launch focuses the running app. If a core already holds the port (e.g. `boomboxd` in a terminal), the app attaches to it with the local token instead of starting another. Linux build needs `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev`.

## Tech stack

Rust on the native side, TypeScript on the UI side; one UI codebase serves the desktop window and the phone.

| Layer | Choice | Why |
| --- | --- | --- |
| Desktop shell | Tauri 2 | ~10 MB binaries vs ~150 MB for Electron; tray, updater built in |
| Core runtime | Rust + tokio | Binds cleanly to native C, COM and Objective-C audio APIs |
| API server | axum (HTTP + WebSocket) | Serves the PWA and the live control channel from one process |
| Discovery | mdns-sd crate | Pure-Rust mDNS so the phone finds the PC automatically |
| Pairing | qrcode crate + random token | Desktop shows a QR; phone scans it; token stored |
| Storage | SQLite (rusqlite, bundled) | Routes, remembered devices, settings, paired clients (token hashes) |
| Shared types | ts-rs | Rust structs generate TS types; phone and desktop never drift |
| Logging | tracing | Needed for debugging flaky Bluetooth |
| UI | React + TypeScript + Vite + Tailwind, built with Bun; look defined in `docs/DESIGN.md` (the whole app is an 80s boom box) | Shared by desktop window and PWA |
| UI state | Zustand, synced over WebSocket | Small, simple, live |
| Phone v1 | PWA (vite-plugin-pwa) | No app store; Android and iOS on day one |
| Phone v2 | Expo / React Native + react-native-zeroconf | Background discovery, lock-screen controls |
| Player mode | mpv (JSON IPC) + yt-dlp sidecar | Same on every OS; any format or URL |
| Phone as speaker | Opus over WebRTC (webrtc-rs) | Low-latency audio to the phone |
| Relay (later) | Cloudflare Workers + Durable Objects | No port forwarding; Tailscale as a stopgap |
| Shipping | GitHub Actions (`.github/workflows/release.yml`) | Linux: .deb, .rpm, AppImage and a headless `boomboxd` tarball for x86_64 + ARM64, built in a Debian 12 container (glibc 2.36, PipeWire 0.3.65 = the oldest supported base); AUR recipe in `packaging/aur`. Windows: NSIS setup + .msi. One-line installers (`install.sh` for `curl … \| sh`, `install.ps1` for `irm … \| iex`) pick the right file from the newest release and check `SHA256SUMS`. Later: .dmg |

### OS backends

| OS | Devices and routing | Media control |
| --- | --- | --- |
| Linux | `pipewire` crate (pipewire-rs) | MPRIS over D-Bus (`zbus` or `mpris` crate) |
| Windows | `windows` crate: WASAPI enumeration, audio sessions, `IAudioPolicyConfig` for per-app output (undocumented; may break with updates) | SMTC (`GlobalSystemMediaTransportControlsSessionManager`) |
| macOS | `objc2` bindings: ScreenCaptureKit capture, replay with `cpal` | MediaRemote is private and increasingly locked down; expect limited support |

## Repo layout

```
boom-box/
  apps/
    desktop/        Tauri 2 app: embeds the core, tray icon + window (`bun run dev`)
    web/            React/Svelte UI: desktop window AND phone PWA
    mobile/         (v2) Expo / React Native app
  crates/
    core/           routing engine, device + stream model, profiles
    api/            axum HTTP + WebSocket server, pairing, mDNS
    backend-linux/  PipeWire + MPRIS
    backend-win/    WASAPI, audio policy, SMTC
    backend-mac/    CoreAudio + ScreenCaptureKit
    player/         built-in player (mpv + yt-dlp)
    daemon/         core service library (`boomboxd::start`) + `boomboxd` CLI (also `--backend mock`)
  packages/
    protocol/       TS types generated from Rust (single source of truth)
  docs/
    BOOMBOX_REFERENCE.md   this file
    DESIGN.md              visual design: the app as an 80s boom box; tokens, anatomy, controls
  site/             the website (GitHub Pages, https://aacronicer.github.io/boom-box/): static page drawn like the app; `site/build.sh` adds the app's fonts, screenshots and icons
  packaging/
    linux/          headless tarball build + `boomboxd.service` (systemd user unit)
    aur/            Arch Linux PKGBUILD (`boom-box-bin`, repackages the release .deb)
  .github/workflows/
    ci.yml          tests on push/PR, install-script checks (shellcheck, PowerShell parse), DCO sign-off check on PRs
    pages.yml       builds `site/` and deploys it to GitHub Pages on site changes and on each published release
    release.yml     Linux packages for x86_64 + ARM64 and the Windows installers on a `v*` tag, drafts the GitHub release
  install.sh        one-line Linux installer: picks .deb / .rpm / AppImage / headless from the newest release, checks SHA256SUMS
  install.ps1       one-line Windows installer: the per-user setup from the newest release, checked against SHA256SUMS
  LICENSE           Apache 2.0
  NOTICE
  TRADEMARKS.md
  CONTRIBUTING.md   DCO sign-off rules
```

Each backend crate implements one shared Rust trait (`AudioBackend`: list devices, list streams, route, set volume, subscribe to events), so the core never touches OS code directly.

## Runtime flow

The core watches devices and apps, keeps a routing table and enforces it through the OS; every screen is just a remote.

1. **Install and launch.** Tray icon appears. The core starts as a background service, detects the OS, loads the matching backend, opens the local DB. macOS asks for screen and audio capture permission.
2. **Find devices.** The backend asks the OS audio server for every output, gives each a stable ID, name and type, and subscribes to hotplug events.
3. **Find streams.** The backend lists active audio sessions and reads OS media sessions (title, artwork, state), then matches them by app. The UI shows device cards and stream cards.
4. **Route a stream.** You drag a stream onto a device. The UI sends `route {stream, device}`. If the device is offline, the route is saved for later and a toast says so. Otherwise the backend applies it (Linux: relink PipeWire node; Windows: set the app's output; macOS: capture and replay), the route is saved, and a `route_changed` event updates every screen.
5. **Route more.** Each route is independent, with its own volume. The core keeps a table like `spotify → jbl 70%`, `chrome → speakers 50%`.
6. **Built-in player (optional).** Paste a URL or pick a file and a device. yt-dlp resolves URLs, the core spawns `mpv --audio-device=<id>`, controls it over IPC, and it shows up as a normal stream card.
7. **Pair the phone.** The core advertises itself over mDNS. You click Connect phone; a QR code holds the PC's address and a one-time token. The phone scans it; a valid token is swapped for a long-lived one stored on both sides. Unpaired devices are rejected.
8. **Control from the phone.** The phone holds a WebSocket. Commands go phone → core (`route`, `volume`, `play`, `next`); events go core → phone (`device_connected`, `track_changed`, `volume_changed`). Play, pause and next go through OS media sessions, so they work with any app.
9. **Profiles.** A profile is a saved routing table plus volumes. Applying it replays each route; missing devices are skipped and flagged.
10. **When things change.** A device disconnects: its streams move to the fallback device and a toast says so. It reconnects: saved routes are re-applied and streams move back.
11. **Background.** Closing the window leaves the core running in the tray; it starts with the computer. The window is just one more client, like the phone.

## Protocol

All clients speak JSON over one WebSocket to the core. The types live in `crates/core/src/protocol.rs` and are generated into `packages/protocol` (`cd packages/protocol && bun run generate`). Every message is an object with a `"type"` field; ids are strings. Protocol version: **5** (v2: routes target a set of devices; v3: `network` device kind, `Device.bluetooth_adapter`, `Device.latency_ms`; v4: `watch_levels` / `levels` for the VU meters; v5: `pairing.on_network` / `pairing.firewall` / `pairing.pin`, `client_paired`, `allow_phones`, `pair_request` / `pair_request_closed` / `answer_pair_request`; v6: `route.only_stream`, `Stream.pinned`). Clients compare `welcome.protocol_version` with their own and ask the user to restart on a mismatch.

**Discovery.** The core advertises an mDNS service (`_boombox._tcp`) with the machine name and API port, TXT records `version` (app version) and `proto` (protocol version). Not advertised when bound to loopback.

**HTTP endpoints.**

| Endpoint | Purpose |
| --- | --- |
| `GET /ws` | WebSocket upgrade (messages capped at 64 KiB) |
| `POST /pair` | `{code, name}` or `{pin, name}` → `{token, server_name}`; 400 malformed, 401 unknown/expired/used code |
| `POST /api/pair-requests` | `{name}` → 201 `{id, expires_in_secs}`: ask to pair without a code; every paired screen gets `pair_request`. One waiting request per address (a new one replaces it), 8 in total (429), 2 minutes each. No auth |
| `GET /api/pair-requests/{id}` | `{status: waiting}` / `{status: approved, token, server_name}` (handed over once) / `{status: denied}` / `{status: expired}`. The phone checks every 1.5 s. No auth |
| `GET /api/info` | `{server_name, protocol_version}`, no auth |
| `GET /*` | The web UI (SPA fallback, so `GET /pair?code=…` loads the app) |

**Pairing.**

1. Desktop sends `create_pairing`; the core answers `pairing` with a QR code encoding `http://<lan-ip>:<port>/pair?code=<one-time-code>`.
2. Phone opens it and calls `POST /pair` with the code and a device name.
3. Core checks the code (single use, short expiry) and returns a long-lived client token. Only a SHA-256 hash of the token is stored.
4. Phone opens `ws://<lan-ip>:<port>/ws` and sends `auth {token}` as its first message within 5 s. Unknown tokens are rejected and the socket is closed.

Two ways without the camera link, for the home-screen app (which can't open a live camera over plain http) and headless setups:

- **Approval:** the phone calls `POST /api/pair-requests` with its name; every paired screen shows *“<name> wants to control Boom Box — from <address>”* with Allow / Deny (`answer_pair_request`); the phone collects its token from `GET /api/pair-requests/{id}`.
- **6-digit code:** each pairing code has a 6-digit twin (`pairing.pin`, also printed by `boomboxd --pair`), typed into the app and sent as `POST /pair {pin}`. Ten wrong pins cancel every outstanding pin (the QR links keep working).

Scanning a photo of the QR also works (zxing, served by the core itself, never a CDN).

Pairing codes are 128-bit random, single use, expire after 5 minutes. WebSocket close codes: **4401** bad or unknown token (client should forget it and re-pair), **4408** no `auth` in time, **1011** the core could not check the token (keep it, retry), **1001** the core is shutting down.

The desktop window authenticates the same way, with a local token the daemon writes to `<data dir>/local-token` (mode 0600). `boomboxd --local-url` prints a signed-in URL (`/#token=…`) for development.

**Requests.** Any command may carry an optional `req_id` (number); the core answers that command with `ack {req_id}` or `error {req_id, message}`.

**Commands (client → core)**

| Message | Payload |
| --- | --- |
| `auth` | `token` (must be the first message) |
| `route` | `stream_id`, `device_ids` (one or more), `only_stream` (optional bool). Routes the stream's whole app to all of them at once and saves the set; offline devices join when they connect. With `only_stream: true` only this stream moves (one browser tab of several) and is *pinned* there: nothing is saved, the app's route and other streams stay, fallback/restore apply to the pin, and it ends with the stream. `unroute` on a pinned stream unpins it (it follows its app again). UIs send `only_stream` when the app has several live streams, unless the user picks “All N tabs” |
| `unroute` | `stream_id` (forget the app's route, back to default device) |
| `forget_route` | `app_id` (delete a saved route only) |
| `set_volume` | `target`: `{"stream": id}` or `{"device": id}`, `level` 0–100 |
| `media` | `stream_id`, `action`: `play`, `pause`, `play_pause`, `next`, `previous` |
| `set_fallback` | `device_id` or `null` (OS default) |
| `create_pairing` | — (answered with `pairing`) |
| `answer_pair_request` | `id`, `allow` (bool): answer a device's `pair_request`; allowing mints its token. Any paired client may answer |
| `allow_phones` | — Open this computer's firewall to phones on the local network (TCP port of the core, local subnet only) through the OS's permission prompt. Only accepted over loopback, i.e. from the desktop window; a phone gets `error`. Linux: ufw or firewalld via `pkexec` (`crates/backend-linux/src/firewall.rs`); Windows: `netsh` elevated through UAC (`crates/backend-win/src/firewall.rs`) |
| `watch_levels` | `on` (bool). Start/stop receiving `levels` on this connection; off by default. The web UI turns it on while its window is visible |
| `play_media` | `source` (file or URL), `device_id` *(phase 3, not yet defined)* |
| `apply_profile` / `save_profile` | `profile_id` / `name` *(phase 3, not yet defined)* |

**Events (core → clients)**

| Message | Payload |
| --- | --- |
| `welcome` | `server_name`, `protocol_version` (after a valid `auth`) |
| `snapshot` | Full state: `devices` (incl. remembered offline ones, `connected: false`), `streams`, `routes`, `fallback_device_id` |
| `device_connected` / `device_disconnected` | `device` record / `device_id` |
| `device_changed` | `device` (name, kind or default flag changed) |
| `stream_started` / `stream_ended` | `stream` record / `stream_id` |
| `stream_changed` | `stream` (app name, title or icon changed) |
| `route_changed` | `stream_id`, `device_ids` (sorted; several on a group, empty while unlinked), `volume` |
| `track_changed` | `stream_id`, `media` (title, artist, album, artwork_url, state, can_* flags) or `null` |
| `volume_changed` | `target`, `level`, `muted` |
| `routes_changed` | `routes`: the full saved-routes table |
| `fallback_changed` | `device_id` or `null` |
| `notice` | `level` (`info`/`warning`/`error`), `text`: toast, e.g. a fallback move or an offline device |
| `pairing` | `url`, `expires_in_secs`, `qr_svg`, `on_network` (false: the computer has no LAN address, no phone can reach the link), `firewall` (`null`, or `{kind: ufw/firewalld/windows, phones_allowed: true/false/null}`; `null` = can't tell, e.g. ufw's rules need root, but a rule Boom Box added is remembered). Only to the requester |
| `pair_request` | `id`, `name`, `address` (its IP), `expires_in_secs`: a device asks to pair, to every client |
| `pair_request_closed` | `id`: answered (anywhere), replaced or gone; screens drop the prompt |
| `client_paired` | `name` of a phone/browser that just paired, to every client. The pairing sheet shows it and fetches a fresh code (so the home-screen app can pair next); otherwise a toast |
| `levels` | `left`, `right`: 0–100, RMS over ~50 ms, linear in dB from −60 dBFS (0) to 0 dBFS (100). ~20 per second while something plays, only to clients that sent `watch_levels {on: true}`. Linux: a passive capture of each busy output's monitor while anyone watches; the loudest output wins |
| `ack` / `error` | `req_id` / `req_id`, `message` (only to the requester) |

**Model notes.** A saved route is per app (`app_id → device_ids`, optional volume); routing one stream moves every live stream of that app that isn't pinned (`Stream.pinned`: routed on its own with `only_stream`). Browsers replace a tab's stream at every song of a playlist and after a long pause, and nothing in PipeWire ties the new stream to the tab (same process, same client; only the title, which changes with the song). So a pin is **handed over**: a new stream of the same app takes an ended pinned stream's devices if it has the same title (`model::title_key`, ignoring YouTube's “(584)” counter; within 30 min: a resumed video) or starts within 4 s of it ending (the next song). Verified live 2026-11-27 with replacing PipeWire streams: the next song lands on the pinned speaker about 0.5 s after it appears.

**Born on the right device (Linux, 0.10.0).** Windows applies an app's output when the app opens a stream (its per-app audio policy); PipeWire links a new stream first and Boom Box used to move it after. Now the engine sends the backend `BirthRoutes` (`AudioBackend::set_birth_routes`) whenever routes, pins or devices change: per app, where its *next* stream starts (a resumed tab's title, a pin hand-over, else the app route, fallback if offline). The PipeWire thread sets `target.object` on a new playback node from its first props, before WirePlumber links it; the engine still corrects anything missed. WirePlumber's own per-app target memory (`node.stream.restore-target`, one target per app, which fought per-tab routes) is switched off in its `sm-settings` while Boom Box runs and restored on exit (`AudioBackend::shutdown`, confirmed by a PipeWire sync); apps Boom Box doesn't route start on the default output meanwhile. Verified live: a playlist's next-song stream was linked straight to its pinned speaker, never to the default; the WirePlumber setting was back on after quitting. With several devices the app plays on all of them in sync; if one disconnects it keeps playing on the rest, if all do it goes to the fallback, and members rejoin when they reconnect. Device ids are stable across reconnects (Linux: PipeWire `node.name`); stream ids only live as long as the stream.

## Roadmap

Build in five phases, easiest platform first, each closed by a demo gate. Phase 1 starts now.

| Phase | Scope | Gate to move on |
| --- | --- | --- |
| **1 · Foundation** (MVP on Linux) | Core + axum WebSocket API, mDNS, QR pairing; Linux PipeWire backend, PWA remote, saved routes, fallback | Route two apps to two devices from the phone |
| **2 · Windows** | WASAPI devices + sessions, per-app output via audio policy; SMTC media control; signed .msi via GitHub Actions | Same demo passes on Windows 10 and 11 |
| **3 · Player + profiles** (v1) | Built-in player (mpv + yt-dlp); profiles, per-route volumes; first public release | v1.0 tagged, installers for Linux and Windows |
| **4 · Mobile + network** (v2) | Native app (Expo), lock-screen controls, background discovery; phone as speaker (Opus over WebRTC); relay for remote access | Phone works as a speaker and a remote off-LAN |
| **5 · macOS** | ScreenCaptureKit capture, replay with cpal; signed .dmg, beta label | — |

Linux comes first because PipeWire makes routing nearly free, so the core, protocol and phone remote get proven before the harder OS backends.

## Licensing and business model

Everything open is Apache 2.0, the Vue/Node model: companies can adopt it freely, and the business lives in hardware, hosted services and pro features. (Not legal advice; get it reviewed before outside funding or a hardware launch.)

- **Why Apache 2.0 over MIT:** same freedom, plus an explicit patent grant with patent retaliation (important once hardware is involved) and a clause that grants no trademark rights.
- **Contributions:** DCO, a `Signed-off-by` line on every commit (as in Linux), enforced by a GitHub check. No CLA unless relicensing ever becomes likely.

| Part | License |
| --- | --- |
| Core, backends, desktop app, phone app, protocol/SDK | Apache 2.0 (public repo) |
| Relay / remote-access service | Closed, paid hosted service |
| Pro / enterprise add-ons (multi-room, fleet management) | Closed, separate repo |
| Hardware firmware and device-specific code | Closed, separate repo |

- **Revenue paths:** an official Boom Box hardware device (the Android model: open platform, your own flagship device), hosted relay and sync subscriptions, pro add-ons, GitHub Sponsors and paid support.
- **Protecting the brand:** `TRADEMARKS.md` says forks are welcome under a different name. "Boombox" is generic and hard to register, so a distinctive product name for the hardware is likely needed. File patents on new hardware ideas before publishing details; public disclosure can block patents in many countries, including India.

## Progress tracker

Tick each step once it works end to end; the stages mirror the whiteboard flowchart.

Status 2026-11-24: core, API, Linux backend (PipeWire + MPRIS) and web UI are built. Verified live on the dev machine over the WebSocket: devices and streams listed, Firefox routed to the built-in speakers and back, volume, MPRIS now-playing. Engine logic for offline routes, fallback and restore is covered by mock-backend tests but still needs a live Bluetooth unplug test. The web UI has not yet been driven in a browser or on a phone. Linux routing sets the stream's `target.object` metadata (like `pactl move-sink-input`) instead of hand-made links, so WirePlumber does not undo it. Device volume lives on the sound card's active output `Route` when the sink has one (read and set there, `save: true`, like `wpctl` and the desktop's volume control); setting the node's own `Props` on such a sink only adds a hidden software volume that the rest of the desktop never shows. Sinks without a route (most Bluetooth, network, virtual) keep using node `Props`. Desktop event sounds (`media.role` Notification/Event, libcanberra `event.id`, files from `/usr/share/sounds`) and speech-dispatcher's silent dummy stream are not listed as apps. Several devices: the core loads `libpipewire-module-combine-stream` into its own process as a group sink (`boombox.group.<hash>`, `combine.latency-compensate = true`) and targets the stream at it by name; groups are unloaded when unused and vanish when Boom Box exits. Verified live 2026-11-24 on built-in speakers + Bluetooth headset.

### 1 · Startup

- [ ] Install and launch: tray icon appears
- [x] Core service starts in the background (Rust)
- [x] Detect the OS and load its backend (Windows / Linux / macOS)
- [ ] macOS: request screen and audio capture permission
- [x] Open the local DB (routes, profiles, paired phones)

### 2 · Discovery

- [x] Ask the OS audio server for every output device
- [x] Give each device an ID, name and type (BT / wired / USB)
- [x] Subscribe to hotplug events (Windows: `IMMNotificationClient`, verified 2026-11-26)
- [x] List active audio sessions (apps making sound)
- [x] Read media sessions: title, artwork, state
- [x] Match sessions to media info by app
- [x] Show device cards and stream cards in the UI

### 3 · Routing a stream

- [ ] Drag a stream onto a device (PC or phone)
- [x] UI sends `route {stream, device}` over WebSocket
- [ ] Device offline: toast, route saved for later
- [x] Linux: relink the PipeWire node
- [x] Windows: set the app's output via audio policy
- [ ] macOS: capture app audio and replay to the device
- [x] Save the route in the DB (auto-applies next time)
- [x] Play one app on several devices at once, in sync (Linux: combine-stream group sink)
- [x] Windows: several devices at once (process loopback copies, the original on the slowest device)
- [x] Broadcast `route_changed`; every screen updates

### 4 · Built-in player

- [ ] Paste a URL or pick a file, choose a device
- [ ] yt-dlp resolves URLs (files skip this)
- [ ] Spawn `mpv --audio-device=<id>`
- [ ] Control mpv over its IPC socket
- [ ] Show it as a normal stream card

### 5 · Phone pairing and remote control

- [ ] Core advertises itself over mDNS
- [x] Connect phone: QR code appears
- [x] QR holds PC address + one-time token
- [x] Phone scans the QR and opens the remote (PWA)
- [x] Validate the token; reject unpaired devices
- [x] Swap for a long-lived token stored on both sides
- [x] WebSocket open: phone ↔ core
- [ ] Commands phone → core: route, volume, play, next
- [x] Play / pause / next via OS media session (Windows: SMTC, verified 2026-11-26)
- [ ] Events core → phone: devices, tracks, volumes

### 6 · When things change + profiles

- [x] Device disconnects: move its streams to the fallback device + toast (verified on Windows 2026-11-26 with a Bluetooth headset)
- [ ] Device reconnects: re-apply saved routes, streams move back
- [ ] Tap a profile: load saved routes + volumes
- [ ] Apply each route; skip and flag missing devices

## Phase 1 status (2026-11-26)

Linux works end to end on the dev machine (Pop!_OS 24.04, COSMIC, PipeWire): routing to one or several devices in sync, device/stream volumes on the card's active route, real-audio VU meters, MPRIS now-playing, the boom box UI, the phone remote (camera link, approval, 6-digit code, photo scan, home-screen app), packaging (`.deb`, `.rpm`, AppImage, headless tarball, AUR recipe) and CI. Not yet verified on real hardware, to pick up when back on Linux:

- Bluetooth speaker disconnect/reconnect: fallback and restore (covered by mock tests only).
- Tray icon, close-to-tray and autostart.
- The firewall prompt (`allow_phones`) on a machine where ufw/firewalld is on (the dev machine's ufw is off).
- mDNS discovery from a phone; an AirPlay speaker.
- The first tagged release through `.github/workflows/release.yml` (ARM64 runners need a public repo).

## Windows development (Phase 2)

**Set up a Windows 10/11 machine:**

1. Git, and Rust via [rustup](https://rustup.rs) (stable, MSVC toolchain).
2. Visual Studio 2022 Build Tools with the *Desktop development with C++* workload (MSVC v143 build tools + a Windows 11 SDK). Without it, rustc falls back to whatever `link.exe` is on `PATH` (Git Bash ships an unrelated GNU one) and every link fails.
3. Turn **Smart App Control** off (Windows Security → App & browser control). While it is on, Windows refuses to run any unsigned new executable, which is every build script and test binary cargo produces (Code Integrity log: *did not meet the Enterprise signing level requirements*). Self-signed certificates don't satisfy it.
4. Bun: `powershell -c "irm bun.sh/install.ps1 | iex"`. WebView2 ships with Windows 10/11.
5. `git clone`, then `bun install`, `cd apps/web && bun run build` (the desktop crate's build needs `apps/web/dist`), `cargo test --workspace`.
6. Installers: `cd apps/desktop && bun run build` → `target/release/bundle/nsis/Boom Box_<ver>_x64-setup.exe` (per-user, ~6 MB) and `bundle/msi/Boom Box_<ver>_x64_en-US.msi` (~8 MB). Tauri fetches NSIS and WiX into `%LOCALAPPDATA%\tauri\` on first use; on the dev machine its downloader failed with `timeout: global` while `curl` got the same files in a second. Workaround: fetch them yourself with the URLs and hashes the CLI expects (Tauri CLI 2.12.6: `nsis-3.13.zip` SHA-1 `DB14F8AF…`, extracted as `NSIS\`, plus `nsis_tauri_utils.dll` v0.5.3 SHA-1 `75197FEE…` in `NSIS\Plugins\x86-unicode\additional\`; `wix314-binaries.zip` SHA-256 `6ac824e1…` extracted as `WixTools314\`). `grep -a` the CLI's `.node` file for `releases/download` to read them for another version.
7. `cargo run -p boomboxd -- --backend mock --local-url` shows the UI with fake devices; `cd apps/desktop && bun run dev` runs the desktop app.

`crates/backend-linux` compiles to nothing on Windows (and `crates/backend-win` on Linux/macOS). `boomboxd` uses the Windows backend by default. Tauri's `bundle.targets` lists Linux formats only: add `msi`/`nsis` for Windows (targets are per platform).

**`crates/backend-win`** (behind `AudioBackend`, `windows` crate 0.62):

| Piece | Windows API |
| --- | --- |
| Devices, default device, hotplug | `IMMDeviceEnumerator`, `IMMNotificationClient` |
| Device volume / mute | `IAudioEndpointVolume` |
| Streams (apps making sound) | `IAudioSessionManager2` + `IAudioSessionControl2` (process id, display name), `IAudioSessionNotification` |
| Stream volume | `ISimpleAudioVolume` per session |
| Per-app output device | `IAudioPolicyConfigFactory` (undocumented, used by EarTrumpet and the Windows *App volume and device preferences* page; GUIDs differ before/after Windows 10 21H1; may break with updates) |
| Now playing + media keys | SMTC: `GlobalSystemMediaTransportControlsSessionManager` |
| VU levels | `IAudioMeterInformation` (per session or per endpoint, no capture needed) |
| Firewall for phones | Windows Defender Firewall: rule for the app on *Private* networks (installer, or `INetFwPolicy2`); implement `core::network::Firewall` |

**Phase 2 status (2026-11-26).** Built and verified live on the dev machine (Windows 11, Realtek headphones/speakers, HDMI, a Bluetooth headset), over the WebSocket and by hand in the UI (device and app volume knobs, play/pause, three apps on three devices, one app on several devices): devices with kind, volume, mute and default flag; one stream per process (app id = exe name, e.g. `firefox`, matching Linux; name from the exe's `FileDescription`); per-app routing through `IAudioPolicyConfigFactory` and back to default (`unroute` clears Windows' own per-app setting, which it otherwise remembers per exe across restarts); stream volume; SMTC now-playing with artwork as a `data:` URL, matched to processes by exe name, Store AUMID, or for Firefox the hash under `Software\Mozilla\Firefox\TaskBarIDs`; VU levels from the endpoints' peak meters (peak/√2 on the RMS scale). Layout: an audio thread (`wasapi.rs`, COM MTA) rescans on `IMMNotificationClient` / `IAudioSessionNotification` wake-ups and every 500 ms; an SMTC thread (`media.rs`) every 1 s and on `SessionsChanged`; a meter thread at 20 Hz while watched; `model.rs` is the pure, unit-tested part. While Windows moves an app, its old session stays active next to the new one for a moment; the model reports the target endpoint (pinned, else default) so clients don't see a one-tick group. Dev tools: `cargo run -p boombox-backend-win --example probe` (read-only dump) and `--example silent_stream -- <secs>` (a silent test stream that follows its per-app default like a browser, for routing tests that don't touch what the user hears).

Not yet verified or built on Windows:

- **Later: reconnect doesn't bring the sound back.** Fallback on disconnect works. On reconnect (Bluetooth headset, 2026-11-26) the engine re-routes Firefox, the backend re-pins it (clear + set when the stale pin already names the device, once more after 1.5 s), Windows then reports Firefox's only active session on the headset and the UI shows it there, yet the sound stays on the fallback until the user re-picks the device. Separately, a fallback move right around a disconnect failed with `E_INVALIDARG` ("The parameter is incorrect") from `SetPersistedDefaultAudioEndpoint`; pinning to the same device works otherwise. Ideas: on `E_INVALIDARG` clear the app's setting and retry; after a reconnect wait for the Bluetooth link to settle, then bounce the app to another device and back to make it reopen its audio; check Windows' own Volume mixer and `examples/sessions.rs` while stuck.
- Bluetooth adapter grouping (`Device.bluetooth_adapter` is `None`; most PCs have one radio).
- The desktop app on Windows: builds, and both installers are produced (`tauri.windows.conf.json` adds the `nsis` + `msi` targets and `icon.ico`; the NSIS installer installs per user, no admin). Installing, the window, tray, close-to-tray and autostart not yet checked by hand. The release workflow builds both installers (the Windows job may fail without blocking the Linux release); `install.ps1` installs the setup silently (`/S`). Signing not done.
- Firewall for phones (`firewall.rs`): status is read over COM (`INetFwPolicy2`, ~30 ms, no admin): off for the profiles in use → no firewall; else the enabled inbound rules for TCP on the core's port and this program decide, a block rule winning (Windows adds one for the program when someone answers *Cancel* to its first "allow this app?" prompt), else the profile's default action. Rules scoped to a Store package, a service or an account (`INetFwRule3` `LocalAppPackageId` / `LocalUserOwner` / `LocalUserAuthorizedList`, `ServiceName`) look like "any program" but don't cover Boom Box and are skipped; without that, Windows' own Store-app rules made every program look allowed. *Allow phones* runs one elevated `cmd /c netsh …` (UAC): deletes the rule named *Boom Box phone remote* and every inbound rule for this program, then adds an allow rule for the program on the core's TCP port, `remoteip=localsubnet`, for the network profiles in use. Status verified on the dev machine (blocked by default on a Private network); the UAC flow and a phone connecting are not yet verified.
- Apps that open a fixed device instead of following their default won't move until they reopen audio (Windows limitation, same as the Settings page).
- Other apps that capture an app's audio (OBS, Discord screen share, Boom Box's own lab tool) show up as streams of their own: their loopback capture appears as a session on the target's output.

**Several devices at once (`multi.rs`, `loopback.rs`).** Windows gives each app one output and has no combine-stream, so Boom Box captures the app (process loopback capture, `ActivateAudioInterfaceAsync` on `VAD\Process_Loopback`, app + child processes, 48 kHz stereo float) and renders a copy on each other device of the group. Measured on the dev machine (2026-11-26, `examples/loopback_lab.rs`, inaudible −80 dBFS tone):

- The capture is taken **after** the app's own volume (100 → −83 dBFS, 50 → −89, 0 → silence), so the original can't be silenced and replayed. The app keeps playing natively on one device, the **primary**: the one with the most latency (estimates by kind: network 1000 ms, Bluetooth 180, HDMI 30, others 10; `Device.latency_ms` wins when known). Each copy is held back by primary − copy latency. The app's volume slider moves the original and the copies together.
- Clock drift against the system clock over 60 s: Realtek headphones −0.2 ppm, speakers −0.6, Bluetooth +0.1, **HDMI +4.7 ppm (≈ 17 ms an hour)**. Shared-mode `GetStreamLatency` reports 0 for every output, hence the estimates.
- Scheduling: every captured packet carries the QPC time the engine mixed it; a copy plays each frame at capture time + offset. Each 5 ms the copy reads its own `IAudioClock` (sample-accurate, unlike `GetCurrentPadding`'s 10 ms steps) and pads with silence or skips when off by > 20 ms, or repeats/drops a single frame when off by > 2 ms; this also absorbs drift. Queues are capped at 3 s.
- Verified: the copy (captured from boomboxd's own process) measures exactly the original's −83.0 dBFS; leaving the group or the app exiting stops the copies; a copy whose device fails drops out and the stream's `device_ids` shrink, so the engine's rejoin logic works unchanged. A repeated `route` with the same set keeps the running group.
- Verified by ear 2026-11-26 on the dev machine: one app on several outputs, in sync, no audible delay between them.
- Still to do: per-device latency calibration (Bluetooth's real delay varies 150–300 ms by model); check process loopback on Windows 10 (documented for 2004+, some reports say build 20348+).

## Open questions and risks

- [x] UI framework: **React** + TypeScript + Vite + Tailwind, with Zustand; tooling runs on **Bun** (no Node). React also carries over to the v2 Expo app. (2026-11-23)
- [x] Storage: **SQLite** via rusqlite (bundled). Routes, devices and paired clients are relational and need safe concurrent writes. (2026-11-23)
- [ ] Where the code lives: repo name decided as **`boom-box`** under the personal account; still open: whether to secure a domain
- [ ] Product name for the future hardware device
- [x] Multi-device playback on Windows: **process loopback capture + Boom Box's own copies**, the original on the slowest device (2026-11-26). A virtual audio driver was rejected: it needs Microsoft's kernel driver signing (EV certificate).
- [ ] Per-tab media decks for browsers: Windows (SMTC) and Linux (MPRIS) see one session per browser, and Windows one audio session for all Firefox tabs (verified 2026-11-26 with two YouTube tabs). Proposed: a Boom Box browser extension (Firefox + Chromium) as another paired client, reporting each tab's media and taking its commands; maybe per-tab output via `setSinkId` later. After the core app is finished. *Linux, done without an extension (2026-11-27):* PipeWire gives each tab its own stream with the tab title (`media.name`), so each tab is its own deck and can be routed on its own (`only_stream`, pinned). The browser's one MPRIS session goes to the one tab it describes (`diff::session_owner`: title match, else the only *running* stream, else none); the other tabs keep their titles and get no media keys, so they can't pause the wrong tab. Per-tab play/pause on Linux, and everything per-tab on Windows, still needs the extension.
- [ ] Licensing boundary for network receivers (proposed 2026-11-24, awaiting decision): open core = local devices, OS network speakers (AirPlay etc.) and one Boom Box receiver at a time (phone as speaker); pro = synchronised multi-room across several receivers, room groups, fleet management.
- [ ] Installable PWA needs HTTPS: service workers only run in a secure context, so over `http://<lan-ip>` the phone gets a live web page but not an installable PWA. Options: self-signed cert + trust step, a local CA, or a relay-provided HTTPS URL (phase 4). *Interim (2026-11-25):* on the LAN's http the remote is added with the browser's Add to Home Screen (full-screen on iOS, a shortcut on Android); an install tip says where that is, or shows an INSTALL key where the browser offers one. Live camera access also needs https, so the home-screen app pairs by **approval** (CONNECT → Allow on the computer) or the **6-digit code**; **SCAN QR** remains: a file input with `capture` opens the camera, the photo is decoded in the page (BarcodeDetector if present, else zxing-wasm at two sizes, loaded on demand); a code from this computer pairs in place, one from another address opens it there. `public/sw.js` (network-first app shell) registers only on non-loopback https, e.g. Tailscale Serve, never in the desktop window.

**Risks**

- **Windows per-app routing relies on an undocumented interface.** A Windows update could break it. Mitigation: isolate it in `backend-win`, test on each Windows release, keep player mode as a fallback.
- **macOS has no native per-app routing.** Capture and replay adds latency and a permission prompt. Mitigation: ship macOS last and label it beta.
- **Bluetooth instability.** Several streams on one adapter can stutter, worse on Wi-Fi/Bluetooth combo chips. Mitigation: Boom Box knows each device's adapter and warns in the device picker when 2+ Bluetooth devices on one radio are grouped; recommends a second USB adapter; network speakers and (later) Boom Box receivers avoid Bluetooth entirely. Later: detect dropouts (xruns) per device and switch to lighter codecs.
- **Media-session coverage varies by app and OS.** Some apps won't expose play/pause or metadata. Mitigation: routing still works; controls degrade gracefully.
- **Unsigned builds don't run under Smart App Control.** Windows 11 machines with Smart App Control on block unsigned new executables outright (no SmartScreen "Run anyway"), so the Windows installer and binaries must be signed. Option: SignPath Foundation (free code signing for open-source projects, from GitHub Actions; key never on a dev machine); paid: OV certificate or Azure Artifact Signing.
- **Code signing costs.** macOS needs an Apple developer account ($99/yr) to avoid Gatekeeper warnings; Windows shows SmartScreen warnings until signed.
