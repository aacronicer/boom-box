// SPDX-License-Identifier: Apache-2.0
//! Boom Box Windows backend.
//!
//! - [`WindowsBackend`]: devices, streams, per-app output and volume through
//!   WASAPI, now playing and media keys through SMTC, VU levels from the
//!   endpoints' peak meters.
//! - [`model`]: the pure part, raw WASAPI/SMTC snapshots turned into the
//!   core's devices and streams and diffed into events. Unit-tested.
//! - `wasapi`: the audio thread (devices, sessions, volumes, hotplug).
//! - `policy`: per-app output through the undocumented `IAudioPolicyConfigFactory`.
//! - `procinfo`: executable, display name and AppUserModelID of a process.
//! - [`firewall`]: lets phones through Windows Defender Firewall.
//! - `media`: the SMTC thread. `meter`: the VU meter thread.
//! - `multi` + [`loopback`]: one app on several devices (capture and copies).

// Windows only; empty elsewhere so the workspace builds on every OS.
#![cfg(windows)]
// COM and Win32 calls are unsafe by nature; each block says why it holds.
#![allow(unsafe_code)]

mod backend;
pub mod firewall;
pub mod loopback;
mod media;
mod meter;
pub mod model;
mod multi;
mod policy;
mod procinfo;
mod wasapi;

pub use backend::WindowsBackend;
