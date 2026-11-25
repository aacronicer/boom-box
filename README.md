# Boom Box

Send each app's audio to the output device you choose (Bluetooth speaker,
wired headphones, USB DAC), all at once, controlled from your desktop or your phone.

> Status: early development (Phase 1, Linux/PipeWire). Not ready for daily use yet.

## Install (Linux)

Needs PipeWire ≥ 0.3.65 with WirePlumber (the default on current distros).
Each [release](https://github.com/aacronicer/boom-box/releases) has packages
for x86_64 and ARM64 (aarch64):

| Distro | File | Install |
| --- | --- | --- |
| Debian 12+, Ubuntu 23.04+, Pop!_OS, Mint | `boom-box_<ver>_amd64.deb` / `_arm64.deb` | `sudo apt install ./boom-box_<ver>_amd64.deb` |
| Fedora 37+, openSUSE Tumbleweed | `boom-box-<ver>-1.x86_64.rpm` / `.aarch64.rpm` | `sudo dnf install ./boom-box-<ver>-1.x86_64.rpm` |
| Arch, Manjaro, EndeavourOS | AUR `boom-box-bin` (`packaging/aur/PKGBUILD`) | `makepkg -si` in that folder |
| Any other distro | `boom-box_<ver>_amd64.AppImage` / `_aarch64.AppImage` | `chmod +x` it and run it |
| No screen (Raspberry Pi, media PC) | `boomboxd-<ver>-linux-<arch>.tar.gz` | unpack, run `./boomboxd --pair`; see `boomboxd.service` inside |

Packages are built by `.github/workflows/release.yml` when a `v*` tag is pushed.

## Phone remote

1. On the computer press **Pair phone**. The phone must be on the same Wi-Fi.
   If a firewall is in the way, the dialog says so and **Allow phones on this
   network** opens it (your password, the system's own prompt).
2. Point the phone's camera at the QR code and open the link: the phone is paired
   and can control Boom Box from the browser right away.
3. Optional: Boom Box shows how to add it to the home screen. Open it from there
   and, if it isn't connected yet, press **Connect** and then **Allow** on the
   computer. No camera needed. You can also type the 6-digit code shown under
   the QR, or photograph the QR with **Scan QR**.

## Run the desktop app (Linux)

```sh
bun install
cd apps/desktop && bun run dev        # builds the UI, starts Boom Box with a tray icon
bun run tauri build --bundles deb     # installable package in target/release/bundle/deb
```

The app runs the core itself; closing the window keeps it in the tray.

## Build (Linux)

Requirements: Rust 1.85+, PipeWire with WirePlumber, `libpipewire-0.3-dev`,
`clang` + `libclang-dev` (for PipeWire bindings), [Bun](https://bun.sh) for the web UI, and for
the desktop app `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev`.

```sh
bun install && (cd apps/web && bun run build)   # web UI -> apps/web/dist
cargo build --workspace
cargo run -p boomboxd -- --local-url --pair     # core on :47800, prints a local URL + phone QR
cargo run -p boomboxd -- --backend mock         # fake devices/streams, no audio needed
cargo test --workspace && (cd apps/web && bun test)
```

UI development with hot reload: run `boomboxd`, then `cd apps/web && bun run dev`
(Vite proxies `/ws`, `/pair` and `/api` to port 47800).

See `docs/BOOMBOX_REFERENCE.md` for the architecture and roadmap,
and `CONTRIBUTING.md` for how to contribute (DCO sign-off required).

## License

Apache 2.0, see `LICENSE`. The Boom Box name is covered by `TRADEMARKS.md`.
