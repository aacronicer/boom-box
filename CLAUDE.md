# Boom Box — instructions for Claude Code

Boom Box is an open-source (Apache 2.0) cross-platform app that routes each app's audio stream to a chosen output device, controlled from the desktop or a phone remote.

**Read `docs/BOOMBOX_REFERENCE.md` before starting any task.** It is the source of truth for architecture, stack, protocol, roadmap and progress.

## Rules

- Follow the architecture: one Rust core owns all routing state; UIs are clients over the WebSocket protocol; OS code lives only in `crates/backend-*` behind the `AudioBackend` trait.
- Work phase by phase as listed in the Roadmap. Current phase: **1 · Foundation (MVP on Linux)**.
- When a step works end to end, tick its box in the **Progress tracker** section of `docs/BOOMBOX_REFERENCE.md` in the same change.
- Protocol changes: update the Rust types first, regenerate `packages/protocol`, then update the Protocol tables in the reference doc.
- Keep the reference doc's Open questions list current: tick a question when it is decided and record the decision.
- Every commit carries a DCO `Signed-off-by:` line.
- New files get the Apache 2.0 license; never add closed-source code (relay, pro add-ons, hardware firmware) to this repo.
- UI work follows `docs/DESIGN.md`: the whole app is drawn as an 80s boom box (handle, speakers, tuning dial, cassette deck). Keep it original (no real brand's model or logo) and usable: 44 px targets, AA contrast, no sideways scroll at 360 px.

## Stack at a glance

Tauri 2 · Rust + tokio · axum (HTTP + WebSocket) · mdns-sd · PipeWire (Linux) · WASAPI + SMTC (Windows) · CoreAudio + ScreenCaptureKit (macOS) · React/Svelte + TypeScript + Vite + Tailwind · PWA phone remote · mpv + yt-dlp player.
