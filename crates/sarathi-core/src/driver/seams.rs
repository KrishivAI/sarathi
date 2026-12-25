// SPDX-License-Identifier: Apache-2.0
//! The seams a host fills besides the session log: the model, the tools and the permission host.

use std::future::Future;
use std::ops::Range;
use std::pin::Pin;
use std::sync::Arc;

use sarathi_context::{ContextError, SpillLimits, SpillStore};
use sarathi_log::{RequestParts, SessionId};
use sarathi_protocol::{CallId, Decision, DeltaKind, ErrorKind, RawJson, ResponseView, ToolOutput};
use sarathi_tools::StopSignal;

use crate::core::{Answer, StopAction, Verdict};
#[cfg(any(feature = "anthropic", feature = "openai"))]
use crate::price::Price;
use crate::profile::ToolDef;

/// A boxed future that can move between threads.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A model answer as received, with what the log stores of it.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    /// The body as received (streaming: the assembled message).
    pub body: RawJson,
    /// The byte range in `body` of the value that becomes the assistant message's `content`.
    pub content: Range<u32>,
    /// What the answer holds; its ranges point into `body`.
    pub view: ResponseView,
    /// The answer's text, when the view does not describe the body.
    pub text: Option<Box<str>>,
    /// The stream as received, for a streamed answer.
    pub sse: Option<String>,
    /// The provider's request id.
    pub request_id: Option<Box<str>>,
    /// The call's cost in micro-dollars, when known.
    pub cost_micros: Option<u64>,
}

impl Received {
    /// An answer of `body` whose `content` is at `content`, described by `view`.
    pub fn new(body: RawJson, content: Range<u32>, view: ResponseView) -> Self {
        Received {
            body,
            content,
            view,
            text: None,
            sse: None,
            request_id: None,
            cost_micros: None,
        }
    }

    /// The same answer with its provider request id.
    #[must_use]
    pub fn with_request_id(mut self, id: impl Into<Box<str>>) -> Self {
        self.request_id = Some(id.into());
        self
    }

    /// The same answer with its cost.
    #[must_use]
    pub fn with_cost(mut self, cost_micros: u64) -> Self {
        self.cost_micros = Some(cost_micros);
        self
    }

    /// The same answer with the cost of its usage at `price`, if there is one.
    #[cfg(any(feature = "anthropic", feature = "openai"))]
    pub(crate) fn priced(mut self, price: Option<Price>) -> Self {
        self.cost_micros = price.map(|p| p.cost_micros(&self.view.usage));
        self
    }

    /// The answer as the core reads it.
    pub(crate) fn answer(&self) -> Answer {
        let mut a = Answer::new(self.body.clone(), self.view.clone());
        a.text.clone_from(&self.text);
        a.cost_micros = self.cost_micros;
        a
    }
}

/// A model call that ended without an answer, after the caller's retries and failover.
///
/// It prints as its kind and its detail; the other fields are for a host that reports or logs more.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind}: {detail}")]
pub struct CallFailure {
    /// The kind of failure.
    pub kind: ErrorKind,
    /// What went wrong, holding no credential.
    pub detail: Box<str>,
    /// The HTTP status, if the server answered.
    pub status: Option<u16>,
    /// The provider's request id.
    pub request_id: Option<Box<str>>,
    /// Attempts made before giving up, after the first.
    pub retries: u32,
}

impl CallFailure {
    /// A failure of `kind`.
    pub fn new(kind: ErrorKind, detail: impl Into<Box<str>>) -> Self {
        CallFailure {
            kind,
            detail: detail.into(),
            status: None,
            request_id: None,
            retries: 0,
        }
    }
}

/// One piece of a streamed answer, as a [`DeltaSink`] receives it.
#[non_exhaustive]
#[derive(Debug, Clone, Copy)]
pub struct Delta<'a> {
    /// The content block of the answer the piece belongs to.
    pub block: u32,
    /// What the piece is.
    pub kind: DeltaKind,
    /// The piece itself.
    pub text: &'a str,
}

/// Where [`ModelCaller::send`] puts the pieces of a streamed answer. Cloneable, so a caller can move it into the
/// task that reads the stream. The default drops them.
#[derive(Clone, Default)]
pub struct DeltaSink(Option<Arc<DeltaFn>>);

type DeltaFn = dyn Fn(Delta<'_>) + Send + Sync;

impl DeltaSink {
    /// A sink that hands each piece to `f`.
    pub fn new(f: impl Fn(Delta<'_>) + Send + Sync + 'static) -> Self {
        DeltaSink(Some(Arc::new(f)))
    }

    /// Pushes one piece of the content block `block` of the answer. The pieces are for display: a caller that sends
    /// a request again after a failure may push some twice, and the answer it returns is the one that counts.
    ///
    /// The driver drops what is pushed after [`ModelCaller::send`] has returned or after the call was cancelled. It
    /// holds at most 4,096 pieces that it has not reported yet and drops what is pushed while it holds that many.
    pub fn push(&self, block: u32, kind: DeltaKind, text: &str) {
        if let Some(f) = &self.0 {
            f(Delta { block, kind, text });
        }
    }
}

impl std::fmt::Debug for DeltaSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeltaSink").finish_non_exhaustive()
    }
}

/// What [`ModelCaller::send`] is given besides the request.
///
/// A host's own caller pushes to `deltas` to stream. The callers in this crate ([`crate::anthropic`] and
/// [`crate::openai`]) push nothing in 0.1, so a run through them has no `Event::Delta`.
#[non_exhaustive]
#[derive(Debug, Clone, Default)]
pub struct SendContext {
    /// Where to push the pieces of a streamed answer.
    pub deltas: DeltaSink,
}

impl SendContext {
    /// A context that sends pieces to `deltas`.
    pub fn new(deltas: DeltaSink) -> Self {
        SendContext { deltas }
    }
}

/// How the driver reaches a model: one provider protocol for the whole session.
///
/// The caller renders what goes into the session prefix and the tool results, builds a request body from the log's
/// [`RequestParts`] (the same parts give the same bytes, so a logged request can be checked against its hash), and
/// makes the call. It never stores anything; the driver logs what it returns.
pub trait ModelCaller: Send + Sync {
    /// A request ready to send.
    type Prepared: Send;

    /// The provider protocol's name in the log (`anthropic-messages`).
    fn protocol(&self) -> &str;

    /// The per-call parameters as the log's recipe stores them.
    fn params(&self) -> RawJson;

    /// The request's `tools` value for these tools, or `None` when the request carries none.
    ///
    /// # Errors
    /// The tools cannot be rendered: the session is not started, rather than started without them.
    fn render_tools(&self, tools: &[ToolDef]) -> Result<Option<RawJson>, CallFailure>;

    /// The block a tool result goes back as.
    fn result_block(&self, call: &CallId, content: &RawJson, is_error: bool) -> RawJson;

    /// Builds the request from `parts`: the body exactly as it will be sent, and the request.
    ///
    /// # Errors
    /// The parts cannot make a request of this protocol.
    fn prepare(&self, parts: &RequestParts<'_>) -> Result<(Vec<u8>, Self::Prepared), CallFailure>;

    /// Makes the call. A caller that streams hands each piece of the answer to [`SendContext::deltas`] as it
    /// arrives; the driver reports it as [`sarathi_protocol::Event::Delta`]. Streaming is optional: the built-in
    /// callers push nothing in 0.1, and the returned [`Received`] alone is what the driver logs. A caller that wraps
    /// another one passes `cx` on.
    fn send(
        &self,
        request: Self::Prepared,
        cx: SendContext,
    ) -> BoxFuture<'_, Result<Received, CallFailure>>;

    /// Reads an answer stored in the log back (`body` and its `content` range), for a resumed turn.
    ///
    /// # Errors
    /// The body is not an answer of this protocol.
    fn read(&self, body: &RawJson, content: Range<u32>) -> Result<Received, CallFailure>;

    /// Counts the input tokens of the request `parts` make, when the provider can (Anthropic `count_tokens`), for a
    /// context check close to a limit. The future must not borrow `parts`. `None` (the default): the driver goes on
    /// with its estimate, as if it were the count.
    fn count_tokens(
        &self,
        parts: &RequestParts<'_>,
    ) -> Option<BoxFuture<'_, Result<u64, CallFailure>>> {
        let _ = parts;
        None
    }
}

/// Where the driver spills tool output over a size limit ([`sarathi_context::SpillStore`]), with the limits.
#[derive(Clone)]
pub struct Spill {
    pub(super) store: Arc<dyn ErasedSpill>,
    pub(super) limits: SpillLimits,
}

impl Spill {
    /// Spills to `store` under `limits`.
    pub fn new<S: SpillStore + 'static>(store: S, limits: SpillLimits) -> Self {
        Spill {
            store: Arc::new(store),
            limits,
        }
    }

    /// The limits.
    pub fn limits(&self) -> &SpillLimits {
        &self.limits
    }
}

impl std::fmt::Debug for Spill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spill")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

/// [`SpillStore`] with boxed futures, so a config can hold any store.
pub(super) trait ErasedSpill: Send + Sync {
    fn put<'a>(
        &'a self,
        session: SessionId,
        call: &'a str,
        bytes: Vec<u8>,
    ) -> BoxFuture<'a, Result<(), ContextError>>;
    fn read<'a>(
        &'a self,
        session: SessionId,
        call: &'a str,
        offset: u64,
        len: usize,
    ) -> BoxFuture<'a, Result<Vec<u8>, ContextError>>;
    fn copy_session(
        &self,
        from: SessionId,
        to: SessionId,
    ) -> BoxFuture<'_, Result<(), ContextError>>;
}

impl<S: SpillStore> ErasedSpill for S {
    fn put<'a>(
        &'a self,
        session: SessionId,
        call: &'a str,
        bytes: Vec<u8>,
    ) -> BoxFuture<'a, Result<(), ContextError>> {
        Box::pin(SpillStore::put(self, session, call, bytes))
    }
    fn read<'a>(
        &'a self,
        session: SessionId,
        call: &'a str,
        offset: u64,
        len: usize,
    ) -> BoxFuture<'a, Result<Vec<u8>, ContextError>> {
        Box::pin(SpillStore::read(self, session, call, offset, len))
    }
    fn copy_session(
        &self,
        from: SessionId,
        to: SessionId,
    ) -> BoxFuture<'_, Result<(), ContextError>> {
        Box::pin(SpillStore::copy_session(self, from, to))
    }
}

/// An erased store seen as a [`SpillStore`] again, for the context crate's functions.
pub(super) struct Erased(pub(super) Arc<dyn ErasedSpill>);

impl SpillStore for Erased {
    fn put(
        &self,
        session: SessionId,
        call: &str,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<(), ContextError>> + Send {
        // The context crate's futures do not borrow the call id: own it.
        let (inner, call) = (self.0.clone(), call.to_owned());
        async move { inner.put(session, &call, bytes).await }
    }
    fn read(
        &self,
        session: SessionId,
        call: &str,
        offset: u64,
        len: usize,
    ) -> impl Future<Output = Result<Vec<u8>, ContextError>> + Send {
        let (inner, call) = (self.0.clone(), call.to_owned());
        async move { inner.read(session, &call, offset, len).await }
    }
    fn copy_session(
        &self,
        from: SessionId,
        to: SessionId,
    ) -> impl Future<Output = Result<(), ContextError>> + Send {
        self.0.copy_session(from, to)
    }
}

/// The tools of a session and the permission rules over them. Implementations may borrow (a host's toolbox that
/// lives for one request); calls are made one at a time.
pub trait Tools: Send + Sync {
    /// The permission rules' verdict on a call. IO-free.
    fn evaluate(&self, tool: &str, input: &RawJson) -> Verdict;

    /// What a call acts on, as [`Tools::evaluate`]'s rules see it: a path, a command. The host's "allow always"
    /// covers later calls of the tool with the same subject; with `None`, only calls with the same input. IO-free.
    ///
    /// Implement it when the rules match on a subject. The log keeps the input, not the subject: a resumed session
    /// calls this again to rebuild what was allowed, so the same input must always give the same subject, also in a
    /// later version of the host.
    fn subject(&self, _tool: &str, _input: &RawJson) -> Option<String> {
        None
    }

    /// Runs a call. `stop` fires when the host interrupts the turn; a side-effecting tool should return soon after,
    /// a read-only one is simply dropped.
    fn run(
        &self,
        call: CallId,
        tool: Box<str>,
        input: RawJson,
        stop: StopSignal,
    ) -> BoxFuture<'_, ToolOutput>;

    /// Whether the session has hooks that [`Tools::check_stop`] asks. Read once, when the session starts or is
    /// resumed. `false`, the default: a turn ends as soon as the model finishes.
    fn has_stop_hooks(&self) -> bool {
        false
    }

    /// Asks the session's stop hooks about a finish: the model wants to end the turn with `reply` (empty when it
    /// gave none). Called only when [`Tools::has_stop_hooks`] is true; the default allows it.
    ///
    /// [`StopAction::Continue`] sends the model back to work with that message, at most
    /// [`crate::MAX_COMPLETION_REFUSALS`] times in a turn (counted together with the completion gate's refusals);
    /// after that the turn ends [`sarathi_protocol::Outcome::RanOut`]. An interrupt or a shutdown drops the future.
    fn check_stop(&self, _reply: String) -> BoxFuture<'_, StopAction> {
        Box::pin(std::future::ready(StopAction::Allow))
    }
}

/// The host's answer to a permission question.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskReply {
    /// Decided now.
    Decided(Decision),
    /// The host asks a person: the answer comes later as [`sarathi_protocol::Op::ToolDecision`].
    Pending,
}

/// What a [`PermissionHost`] is asked.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct AskContext<'a> {
    /// The call that needs a decision.
    pub call: &'a CallId,
    /// The tool's name.
    pub tool: &'a str,
    /// The call's input, as the model wrote it.
    pub input: &'a RawJson,
    /// What the call acts on, such as a path or a command: an "always allow" answer covers later calls of `tool`
    /// on the same subject, or, without one, only calls with the same input. Show it to the person who decides.
    pub subject: Option<&'a str>,
}

impl<'a> AskContext<'a> {
    /// A question about `call`, for a host that tests its own answers.
    pub fn new(
        call: &'a CallId,
        tool: &'a str,
        input: &'a RawJson,
        subject: Option<&'a str>,
    ) -> Self {
        AskContext {
            call,
            tool,
            input,
            subject,
        }
    }
}

/// Who answers when a permission rule says to ask.
pub trait PermissionHost: Send + Sync {
    /// Asked once per call that needs a decision. It does not wait: a host that must ask a person returns
    /// [`AskReply::Pending`] and sends the answer later as [`sarathi_protocol::Op::ToolDecision`].
    fn ask(&self, cx: &AskContext<'_>) -> AskReply;
}

/// A host with no one to ask: every question is answered with a denial.
#[derive(Debug, Clone, Copy, Default)]
pub struct DenyAsks;

impl PermissionHost for DenyAsks {
    fn ask(&self, _: &AskContext<'_>) -> AskReply {
        AskReply::Decided(Decision::Deny {
            reason: "no one is available to allow this call".into(),
        })
    }
}

/// A host whose questions are answered later, through ops.
#[derive(Debug, Clone, Copy, Default)]
pub struct AskByOp;

impl PermissionHost for AskByOp {
    fn ask(&self, _: &AskContext<'_>) -> AskReply {
        AskReply::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_failure_passes_through_a_boxed_error() {
        fn host() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Err(CallFailure::new(
                ErrorKind::InvalidRequest,
                "no model is set",
            ))?
        }
        let text = host().err().map(|e| e.to_string());
        assert_eq!(text.as_deref(), Some("invalid_request: no model is set"));
    }
}
