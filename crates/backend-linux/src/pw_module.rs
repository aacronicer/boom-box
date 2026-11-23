// SPDX-License-Identifier: Apache-2.0
//! Loading PipeWire modules into our own process. pipewire-rs has no safe
//! wrapper for `pw_context_load_module`, so this is the one place with FFI.
//!
//! A module loaded here lives in Boom Box's process: its nodes disappear when
//! the module is dropped or Boom Box exits, so nothing is left behind.

#![allow(unsafe_code)]

use std::ffi::CString;
use std::ptr::NonNull;

use pipewire as pw;

/// A loaded module; dropping it unloads the module and destroys its nodes.
pub struct Module(NonNull<pw::sys::pw_impl_module>);

impl Module {
    /// Loads `name` (e.g. `libpipewire-module-combine-stream`) with SPA-JSON `args`.
    /// Must be called on the thread that owns `context`.
    pub fn load(context: &pw::context::Context, name: &str, args: &str) -> Option<Module> {
        let name = CString::new(name).ok()?;
        let args = CString::new(args).ok()?;
        // SAFETY: `context` is a live context owned by this thread; the strings
        // are valid NUL-terminated C strings that outlive the call; a null
        // properties pointer is allowed. PipeWire copies what it keeps.
        let ptr = unsafe {
            pw::sys::pw_context_load_module(
                context.as_raw_ptr(),
                name.as_ptr(),
                args.as_ptr(),
                std::ptr::null_mut(),
            )
        };
        NonNull::new(ptr).map(Module)
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: the pointer came from a successful `pw_context_load_module`
        // and is destroyed exactly once, on the owning thread (Module is !Send).
        unsafe { pw::sys::pw_impl_module_destroy(self.0.as_ptr()) }
    }
}
