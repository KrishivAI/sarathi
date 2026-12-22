// SPDX-License-Identifier: Apache-2.0
//! The answers to a turn's permission questions.

use std::sync::Arc;

use sarathi::agent::driver::{AskByOp, AskReply, DenyAsks, Handle, PermissionHost};
use sarathi::protocol::{CallId, Decision, Op, RawJson};
use sarathi::tools::{BoxFuture, StopSignal};
use tokio::sync::mpsc;

use crate::turn::Turn;

/// Answers when a permission rule says to ask: the host program's callback.
pub trait Approver: Send + Sync {
    /// Decides whether the tool `tool` may run with `input`. The questions of a turn come one after another.
    ///
    /// `stop` fires when the turn is interrupted; the future is dropped then, and its answer is no longer wanted.
    fn decide<'a>(
        &'a self,
        tool: &'a str,
        input: &'a RawJson,
        stop: StopSignal,
    ) -> BoxFuture<'a, Decision>;
}

/// Who the driver asks: nobody, or the turn's [`Asks`] through its events.
pub(crate) enum Host {
    Deny(DenyAsks),
    ByOp(AskByOp),
}

impl PermissionHost for Host {
    fn ask(&self, call: &CallId, tool: &str, input: &RawJson) -> AskReply {
        match self {
            Host::Deny(host) => host.ask(call, tool, input),
            Host::ByOp(host) => host.ask(call, tool, input),
        }
    }
}

/// One turn's questions, answered in order by a task that ends with the turn.
pub(crate) struct Asks {
    queue: mpsc::UnboundedSender<Ask>,
    handle: Handle,
    turn: Arc<Turn>,
}

impl Asks {
    pub(crate) fn start(approver: Arc<dyn Approver>, handle: Handle, turn: Arc<Turn>) -> Self {
        let (queue, mut inbox) = mpsc::unbounded_channel::<Ask>();
        let stop = turn.stop().clone();
        tokio::spawn(async move {
            while let Some(ask) = inbox.recv().await {
                let decision = tokio::select! {
                    biased;
                    () = stop.stopped() => return,
                    decision = approver.decide(&ask.tool, &ask.input, stop.clone()) => decision,
                };
                ask.answer(decision);
            }
        });
        Self {
            queue,
            handle,
            turn,
        }
    }

    pub(crate) fn ask(&self, call: CallId, tool: Box<str>, input: RawJson) {
        // If the task is gone the question comes back, and its drop denies the call.
        drop(self.queue.send(Ask {
            call,
            tool,
            input,
            handle: self.handle.clone(),
            turn: Arc::clone(&self.turn),
            answered: false,
        }));
    }
}

/// A question. Dropping it without an answer denies the call, so the turn never waits for ever.
struct Ask {
    call: CallId,
    tool: Box<str>,
    input: RawJson,
    handle: Handle,
    turn: Arc<Turn>,
    answered: bool,
}

impl Ask {
    fn answer(mut self, decision: Decision) {
        self.send(decision);
    }

    fn send(&mut self, decision: Decision) {
        self.answered = true;
        // The driver reports an answer nobody waits for as an error, so none follows an interrupt or the turn's end.
        self.turn.while_wanted(|| {
            self.handle.send(Op::ToolDecision {
                call: self.call.clone(),
                decision,
            });
        });
    }
}

impl Drop for Ask {
    fn drop(&mut self) {
        if !self.answered {
            self.send(Decision::Deny {
                reason: "the permission callback did not answer".into(),
            });
        }
    }
}
