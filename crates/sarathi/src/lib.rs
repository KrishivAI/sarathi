// SPDX-License-Identifier: Apache-2.0
//! Sarathi: an embeddable agent harness (layer S5, the facade).
//!
//! One dependency for a host: each layer crate is re-exported under a short name, and the run loop's main types sit
//! at the root. [`AgentBuilder`] puts a model, a system prompt and tools together into an
//! [`agent::driver::Driver`]; `examples/offline_agent.rs` is a whole agent that needs no network and no key.
//!
//! | Module | Crate | Layer |
//! |---|---|---|
//! | [`protocol`] | `sarathi-protocol` | S0: shared types |
//! | [`provider`] | `sarathi-provider` | S1: provider wire clients |
//! | [`session_log`] | `sarathi-log` | S1: the session log |
//! | [`tools`] | `sarathi-tools` | S2: tools, permissions, hooks |
//! | [`context`] | `sarathi-context` | S2: context management |
//! | [`agent`] | `sarathi-core` | S3: the run loop and its driver |
//!
//! Features pass through to the layer crates: `anthropic` and `openai` (callers in `sarathi-core`), `jsonl`
//! (`sarathi-log`'s file store), `fs` (`sarathi-context`'s file spill store). All are on by default.
//!
//! No module shares a name with a standard or common crate (`core`, `std`, `alloc`, `log`), so a host can
//! glob-import the facade and keep those paths:
//!
//! ```
//! use sarathi::*;
//! use core::mem::swap;
//!
//! let (mut a, mut b) = (1, 2);
//! swap(&mut a, &mut b);
//! assert_eq!(core::cmp::max(a, b), 2);
//! let _: Option<Limits> = None;
//! ```

mod builder;

pub use sarathi_context as context;
pub use sarathi_core as agent;
pub use sarathi_log as session_log;
pub use sarathi_protocol as protocol;
pub use sarathi_provider as provider;
pub use sarathi_tools as tools;

pub use crate::builder::{Agent, AgentBuilder, BuildError};
pub use sarathi_core::{Core, CoreConfig, Limits, StepProtocol};

#[cfg(all(doctest, feature = "anthropic"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
