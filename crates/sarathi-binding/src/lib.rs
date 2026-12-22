// SPDX-License-Identifier: Apache-2.0
//! What Sarathi's language bindings share, with nothing of any one language in it.
//!
//! - [`Session`]: a task that owns the driver. The binding holds a sender for turns and reads each [`Turn`]'s events.
//! - [`Approver`]: who answers when a permission rule says to ask.
//! - [`event_json`]: an event as the JSON object every binding hands out.
//! - [`Model`]: a model by provider and name, or a script for tests.
//! - [`schema`]: a tool's parameters, as JSON Schema and as a check of the arguments.
//!
//! A turn is never cut by dropping its future, which would leave it open in the log as a crash does: a reader that
//! goes away interrupts the turn, and the task lets it end.

mod approve;
mod event;
mod models;
pub mod schema;
mod session;
mod turn;

pub use crate::approve::Approver;
pub use crate::event::event_json;
pub use crate::models::{Caller, Model, ModelError, Provider};
pub use crate::session::{NoTurn, Refused, Session, SessionConfig, StartError};
pub use crate::turn::{Next, Turn, TurnError};
