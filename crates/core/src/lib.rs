// SPDX-License-Identifier: Apache-2.0
//! Boom Box core: the routing engine, the device/stream model, the client
//! protocol types, the `AudioBackend` trait and local storage.
//!
//! The core owns all routing state. OS code lives in `crates/backend-*`; UIs are
//! clients over the WebSocket protocol defined in [`protocol`].

pub mod backend;
pub mod engine;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod model;
pub mod network;
pub mod protocol;
pub mod store;

pub use backend::{AudioBackend, BackendError, BackendEvent, BackendResult};
pub use engine::{Engine, EngineError, EngineResult};
pub use store::Store;

#[cfg(test)]
mod engine_tests;
