// SPDX-License-Identifier: Apache-2.0
//! What the addon exports. Shells only: a test does not build them. Every export runs behind a guard, and an error's
//! message is the JSON of a [`Fault`].
//!
//! The classes start with `Sarathi`: a host links them into its own addon, where two classes of one name become one.

use std::sync::Arc;

use napi::bindgen_prelude::{FnArgs, Promise};
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi::{Error, Result, Status};
use napi_derive::napi;
use sarathi::tools::BoxFuture;

use crate::callback::{Callback, Gone};
use crate::errors::{Fault, guard, guard_async};
use crate::session;

/// A call's number, and its input or `null` to stop it.
type Args = FnArgs<(u32, Option<String>)>;

/// A function that does not keep the process alive (weak), called without an error argument.
type Function = ThreadsafeFunction<Args, Promise<String>, Args, Status, false, true>;

impl Callback for Function {
    fn call(&self, call: u32, input: String) -> BoxFuture<'_, std::result::Result<String, Gone>> {
        Box::pin(async move {
            // Not `call_async`: with that a function that throws ends the process.
            let answer = self.call_async_catch((call, Some(input)).into()).await;
            answer.map_err(|_| Gone)?.await.map_err(|_| Gone)
        })
    }

    fn cancel(&self, call: u32) {
        // Not sent when the event loop has ended: then nothing works on the call.
        let mode = ThreadsafeFunctionCallMode::NonBlocking;
        let _ = self.call((call, None).into(), mode);
    }
}

fn thrown(fault: Fault) -> Error {
    Error::new(Status::GenericFailure, fault.json())
}

/// An agent's checked options.
#[napi]
pub struct SarathiAgent(session::Agent);

#[napi]
impl SarathiAgent {
    /// Checks the options, a JSON object.
    #[napi(constructor)]
    pub fn new(options: String) -> Result<Self> {
        guard(|| session::Agent::new(&options).map(Self)).map_err(thrown)
    }

    /// Starts a session with the functions of the tools, in the order of the options. With `stored`, an id, it goes on
    /// with that session.
    #[napi]
    pub async fn start(
        &self,
        tools: Vec<Function>,
        permissions: Option<Function>,
        stored: Option<String>,
    ) -> Result<SarathiSession> {
        let shared = |f| Arc::new(f) as Arc<dyn Callback>;
        let tools = tools.into_iter().map(shared).collect();
        let permissions = permissions.map(shared);
        let session = guard_async(self.0.start(tools, permissions, stored.as_deref())).await;
        session.map(SarathiSession).map_err(thrown)
    }
}

/// A session.
#[napi]
pub struct SarathiSession(session::Session);

#[napi]
impl SarathiSession {
    /// The session's id.
    #[napi]
    pub fn id(&self) -> Result<String> {
        guard(|| Ok(self.0.id())).map_err(thrown)
    }

    /// Starts a turn.
    #[napi]
    pub fn run(&self, text: String) -> Result<SarathiTurn> {
        guard(|| self.0.run(&text).map(SarathiTurn)).map_err(thrown)
    }

    /// Whether the stored session ended in the middle of a turn.
    #[napi]
    pub fn unfinished(&self) -> Result<bool> {
        guard(|| Ok(self.0.unfinished())).map_err(thrown)
    }

    /// Goes on with the turn that was cut short.
    #[napi]
    pub fn finish(&self) -> Result<SarathiTurn> {
        guard(|| self.0.finish().map(SarathiTurn)).map_err(thrown)
    }

    /// Adds a message to the running turn.
    #[napi]
    pub fn steer(&self, text: String) -> Result<()> {
        guard(|| self.0.steer(&text)).map_err(thrown)
    }

    /// Asks the running turn to stop.
    #[napi]
    pub fn interrupt(&self) -> Result<()> {
        guard(|| {
            self.0.interrupt();
            Ok(())
        })
        .map_err(thrown)
    }
}

/// A turn; collecting it interrupts the turn.
#[napi]
pub struct SarathiTurn(session::Turn);

#[napi]
impl SarathiTurn {
    /// The next event's JSON, or `null` after the last. One call at a time.
    #[napi]
    pub async fn next(&self) -> Result<Option<String>> {
        guard_async(self.0.next()).await.map_err(thrown)
    }

    /// Reads the turn to its end, for its reply.
    #[napi]
    pub async fn answer(&self) -> Result<String> {
        guard_async(self.0.answer()).await.map_err(thrown)
    }

    /// The JSON of how the turn ended, or `null` while it runs.
    #[napi]
    pub fn end(&self) -> Result<Option<String>> {
        guard(|| self.0.end()).map_err(thrown)
    }

    /// Asks this turn to stop, unless it ended.
    #[napi]
    pub fn interrupt(&self) -> Result<()> {
        guard(|| {
            self.0.interrupt();
            Ok(())
        })
        .map_err(thrown)
    }

    /// Interrupts the turn for a reader that goes away: it gets no more events.
    #[napi]
    pub fn close(&self) -> Result<()> {
        guard(|| {
            self.0.close();
            Ok(())
        })
        .map_err(thrown)
    }
}
