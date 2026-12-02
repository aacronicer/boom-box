# Boom Box

**Send each app's sound to the speaker you choose, and control it all from your desktop or your phone.**

Spotify on the Bluetooth speaker, a YouTube video on your headphones, a game on
the TV, at the same time. Or one app on several speakers at once, in sync.
Boom Box remembers where each app goes and puts it back there next time.

![Beta](https://img.shields.io/badge/status-beta-ff5a36)
![Version 0.10.2](https://img.shields.io/badge/version-0.10.2-informational)
![Linux first](https://img.shields.io/badge/Linux-first-2ea44f)
![Windows 10 · 11](https://img.shields.io/badge/Windows-10%20%C2%B7%2011-0078d4)
[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)

<p align="center">
  <img src="docs/images/boombox-desktop.png" alt="Boom Box on the desktop: an 80s boom box with VU meters, a twin cassette deck of playing apps and the speakers they play on" width="72%">
  &nbsp;
  <img src="docs/images/boombox-phone.png" alt="The Boom Box phone remote" width="22%">
</p>

**Website:** [aacronicer.github.io/boom-box](https://aacronicer.github.io/boom-box/)

> **Beta.** Boom Box works day to day on Linux and Windows, but things may still
> change or break between versions. Please [report what you find](https://github.com/aacronicer/boom-box/issues).

## What it does

- **Every app on its own speaker.** Drag a cassette onto a speaker, or press
  **Route** and pick one. Boom Box remembers the choice per app.
- **One app on several speakers at once,** kept in sync, including a mix of
  Bluetooth, wired, USB and HDMI. If one disconnects, the others keep playing.
- **Browser tabs on their own speakers** (Linux): two YouTube tabs can play on
  two different speakers, and a playlist stays put from song to song.
- **Fallback and restore:** when a speaker disconnects, its apps move to the
  fallback speaker you picked, and come back when it reconnects.
- **Your phone as the remote:** scan a QR code, or pair the home-screen app by
  pressing **Allow** on the computer. No account, no cloud: everything stays on
  your network.
- **Now playing and media keys** for apps that publish them (Spotify, browsers,
  most players), per-app and per-speaker volume, and real VU meters.
- **Looks like an 80s boom box,** in a dark or a silver finish that follows your
  system theme.

## Install

### One line

**Linux** (any distro, x86_64 or ARM64), in a terminal:

```sh
curl -fsSL https://raw.githubusercontent.com/aacronicer/boom-box/main/install.sh | sh
```

**Windows 10 / 11**, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/aacronicer/boom-box/main/install.ps1 | iex
```

Both fetch the newest release, check it against the release's `SHA256SUMS`, and
install it the way your system expects. On Linux that means the `.deb` or `.rpm`
(asking for your password once), or else the AppImage with an app-menu entry.
On Windows it's the per-user setup, with no admin rights needed. You can
[read the scripts](install.sh) before running them. Linux options go after
`sh -s --`, for example `| sh -s -- --headless` for the core alone as a
background service, or `--version 0.10.2`, or `--dry-run`. macOS isn't
supported yet.

Or download a package yourself:

### Linux

Needs PipeWire 0.3.65 or newer with WirePlumber, the default on current
distros. Each [release](https://github.com/aacronicer/boom-box/releases) has
packages for x86_64 and ARM64 (aarch64):

| Distro                                    | File                                                  | Install                                                           |
| ----------------------------------------- | ----------------------------------------------------- | ----------------------------------------------------------------- |
| Debian 12+, Ubuntu 23.04+, Pop!\_OS, Mint | `boom-box_<ver>_amd64.deb` / `_arm64.deb`             | `sudo apt install ./boom-box_<ver>_amd64.deb`                     |
| Fedora 37+, openSUSE Tumbleweed           | `boom-box-<ver>-1.x86_64.rpm` / `.aarch64.rpm`        | `sudo dnf install ./boom-box-<ver>-1.x86_64.rpm`                  |
| Arch, Manjaro, EndeavourOS                | AUR `boom-box-bin` (recipe in `packaging/aur/`)       | `makepkg -si` in that folder                                      |
| Any other distro                          | `boom-box_<ver>_amd64.AppImage` / `_aarch64.AppImage` | `chmod +x` it and run it                                          |
| No screen (Raspberry Pi, media PC)        | `boomboxd-<ver>-linux-<arch>.tar.gz`                  | unpack, run `./boomboxd --pair`; a systemd user service is inside |

Open **Boom Box** from your app menu. Closing the window keeps it running in the
tray; the tray menu can start it with your computer.

### Windows

Windows 10 (version 2004 or later) or Windows 11. From the
[release](https://github.com/aacronicer/boom-box/releases), run
`boom-box_<ver>_x64-setup.exe` (installs for your user, no admin needed), or use
the `.msi` for managed installs.

The beta isn't code-signed yet: Windows SmartScreen shows _"Windows protected
your PC"_. Choose **More info → Run anyway**. On PCs with **Smart App Control**
turned on, Windows blocks unsigned apps entirely until signing is in place.

### Phone remote

1. On the computer, press **Pair phone**. The phone must be on the same Wi-Fi.
   If a firewall is in the way, the dialog says so and **Allow phones on this
   network** opens it, using the system's own password prompt.
2. Point the phone's camera at the QR code and open the link. The phone is paired
   and controls Boom Box from the browser right away.
3. Optional: add Boom Box to the home screen (the app shows how). Open it from
   there and press **Connect**, then **Allow** on the computer. You can also
   type the 6-digit code shown under the QR code.

## Status and limitations

- **Linux** is the main platform (PipeWire). **Windows** has the same features
  except per-tab browser routing (Windows gives a browser one audio session for
  all its tabs). **macOS** is planned.
- On Windows, when a Bluetooth device reconnects, its apps don't always get
  their sound back yet; fallback on disconnect works.
- Browsers expose play/pause for one tab at a time, so only the tab the browser
  considers active has working media keys. A browser extension for per-tab
  controls is planned.
- The phone remote talks to your computer over plain HTTP on your own network,
  so it can't use a live camera viewfinder; pairing works by link, approval or
  code instead.

The roadmap and progress are in [`docs/BOOMBOX_REFERENCE.md`](docs/BOOMBOX_REFERENCE.md).

## How it works

One Rust core owns all routing state and remembers your choices in a small
SQLite database. It talks to the operating system through a backend per OS
(PipeWire and MPRIS on Linux; WASAPI, the per-app audio policy and SMTC on
Windows) and serves the web UI and a WebSocket API. The desktop window (Tauri)
and the phone remote (a PWA) are both clients of that API. The design is
described in [`docs/DESIGN.md`](docs/DESIGN.md).

## Build from source

Requirements: Rust (stable), [Bun](https://bun.sh), and:

- **Linux:** PipeWire with WirePlumber, `libpipewire-0.3-dev`, `clang`,
  `libclang-dev`, and for the desktop app `libwebkit2gtk-4.1-dev libgtk-3-dev
libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev`.
- **Windows:** Visual Studio 2022 Build Tools with _Desktop development with
  C++_. See _Windows development_ in the reference doc.

```sh
bun install
(cd apps/web && bun run build)                  # the web UI, needed by the desktop app
cargo test --workspace && (cd apps/web && bun test)
cd apps/desktop && bun run dev                  # the desktop app with its tray icon
bun run tauri build                             # installers in target/release/bundle
```

Without audio hardware, `cargo run -p boomboxd -- --backend mock --local-url`
runs the core with fake speakers and apps and prints a URL for the UI.

## Contributing

Contributions are welcome. Read [`CONTRIBUTING.md`](CONTRIBUTING.md) first:
every commit needs a DCO sign-off (`git commit -s`), and there is no CLA.

## License

Boom Box is free and open-source software under the
[Apache License 2.0](LICENSE). Bundled third-party components are listed in
[`NOTICE`](NOTICE). The "Boom Box" name and logo are not covered by the
license; see [`TRADEMARKS.md`](TRADEMARKS.md).

---

Built by [@aacronicer](https://github.com/aacronicer) with [Claude]
