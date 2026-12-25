// SPDX-License-Identifier: Apache-2.0
//! Sarathi for Node: the native half of the binding. The public API is the TypeScript half, in `js/`; what this
//! crate exports is private to it: JSON strings in, JSON strings and errors whose message is JSON out.
//!
//! A host that ships its own addon links this crate and names it once (`extern crate sarathi_node;`), which puts the
//! exports into that addon.

mod callback;
mod config;
mod errors;
// A test binary cannot link Node-API, so the exports are left out of it and hold no logic.
#[cfg(not(test))]
mod exports;
mod permit;
mod session;
mod tool;

#[cfg(test)]
mod fake;
