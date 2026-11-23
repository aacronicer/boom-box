# Contributing to Boom Box

Thanks for helping! Read `docs/BOOMBOX_REFERENCE.md` first: it describes the
architecture, protocol, roadmap and what is being worked on now.

## Developer Certificate of Origin (DCO)

Every commit must carry a `Signed-off-by:` line certifying that you wrote the
change or otherwise have the right to submit it under the project's license
(see https://developercertificate.org/). Git adds it for you:

```sh
git commit -s -m "core: add fallback device"
```

The name and email must match the commit author. A GitHub check rejects pull
requests whose commits are not signed off. There is no CLA.

## Licensing

All code in this repository is Apache 2.0. New source files start with:

```
// SPDX-License-Identifier: Apache-2.0
```

Do not add closed-source code (relay service, pro add-ons, hardware firmware).

## Ground rules

- One Rust core owns all routing state; UIs are clients over the WebSocket protocol.
- OS-specific code lives only in `crates/backend-*` behind the `AudioBackend` trait.
- Protocol changes: change the Rust types in `crates/core/src/protocol.rs`, run
  `cargo test -p boombox-core export_bindings` to regenerate `packages/protocol`,
  then update the Protocol tables in the reference doc.
- Run `cargo fmt`, `cargo clippy --workspace` and `cargo test --workspace` before pushing.
