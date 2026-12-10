// SPDX-License-Identifier: Apache-2.0
//! Sarathi: an embeddable agent harness (layer S5, the facade).
//!
//! One dependency for a host: each layer crate is re-exported under a short name, and the run loop's main types sit
//! at the root. The builder and the example agent come later; until then a host builds a [`core::driver::Driver`]
//! itself.
//!
//! | Module | Crate | Layer |
//! |---|---|---|
//! | [`protocol`] | `sarathi-protocol` | S0: shared types |
//! | [`provider`] | `sarathi-provider` | S1: provider wire clients |
//! | [`log`] | `sarathi-log` | S1: the session log |
//! | [`tools`] | `sarathi-tools` | S2: tools, permissions, hooks |
//! | [`context`] | `sarathi-context` | S2: context management |
//! | [`core`] | `sarathi-core` | S3: the run loop and its driver |
//!
//! Features pass through to the layer crates: `anthropic` and `openai` (callers in `sarathi-core`), `jsonl`
//! (`sarathi-log`'s file store), `fs` (`sarathi-context`'s file spill store). All are on by default.

pub use sarathi_context as context;
pub use sarathi_core as core;
pub use sarathi_log as log;
pub use sarathi_protocol as protocol;
pub use sarathi_provider as provider;
pub use sarathi_tools as tools;

pub use sarathi_core::{Core, CoreConfig, Limits, StepProtocol};
