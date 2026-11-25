// SPDX-License-Identifier: Apache-2.0
//! Boom Box Linux backend.
//!
//! - [`mpris`]: now-playing info and media control for desktop apps over MPRIS (D-Bus).
//! - [`firewall`]: lets phones through ufw or firewalld (the system password prompt).
//!
//! - [`PipeWireBackend`] (default `pipewire` feature): devices, streams, routing
//!   and volume through PipeWire, with [`mpris::MediaSessions`] merged into streams.
//! - [`graph`] / [`diff`]: the pure graph model and event diffing, testable
//!   without libpipewire.

// Linux only; empty elsewhere so the workspace builds on every OS.
#![cfg(target_os = "linux")]

pub mod diff;
pub mod firewall;
pub mod graph;
pub mod mpris;
#[cfg(feature = "pipewire")]
mod meter;
#[cfg(feature = "pipewire")]
mod pipewire_backend;
#[cfg(feature = "pipewire")]
mod pw_module;
#[cfg(feature = "pipewire")]
mod pw_thread;

#[cfg(feature = "pipewire")]
pub use pipewire_backend::PipeWireBackend;
