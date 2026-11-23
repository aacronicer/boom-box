# Boom Box

Send each app's audio to the output device you choose (Bluetooth speaker,
wired headphones, USB DAC), all at once, controlled from your desktop or your phone.

> Status: early development (Phase 1, Linux/PipeWire). Not ready for daily use yet.

## Build (Linux)

Requirements: Rust 1.85+, PipeWire with WirePlumber, `libpipewire-0.3-dev`,
`clang` + `libclang-dev` (for PipeWire bindings), and [Bun](https://bun.sh) for the web UI.

```sh
cargo build --workspace
cargo run -p boomboxd            # starts the core on port 47800
cargo run -p boomboxd -- --backend mock   # fake devices/streams, no audio needed
```

See `docs/BOOMBOX_REFERENCE.md` for the architecture and roadmap,
and `CONTRIBUTING.md` for how to contribute (DCO sign-off required).

## License

Apache 2.0, see `LICENSE`. The Boom Box name is covered by `TRADEMARKS.md`.
