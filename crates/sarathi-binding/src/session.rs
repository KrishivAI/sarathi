// SPDX-License-Identifier: Apache-2.0
//! A session as an actor: a task owns the driver, the binding holds a [`Session`].

use std::future::poll_fn;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;

use sarathi::agent::driver::{AskByOp, DenyAsks, DriverError, Handle, ModelCaller, PermissionHost};
use sarathi::protocol::{Event, Op, RawJson, SessionId};
use sarathi::session_log::{JsonlStore, LogStore};
use sarathi::tools::{BoxFuture, CallContext, Mode, Tool, ToolSet, Toolbox};
use sarathi::{Agent, AgentBuilder, BuildError, Limits};
use tokio::sync::mpsc;

use crate::approve::{Approver, Asks, Host};
use crate::models::{Caller, Model, ModelError};
use crate::turn::{Running, Turn, TurnError};

/// What a session is started with.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// The model.
    pub model: Model,
    /// The system prompt.
    pub system: String,
    /// The folder of the session logs; in memory when absent.
    pub store: Option<PathBuf>,
    /// The permission mode.
    pub mode: Mode,
    /// Model calls per turn; the core's own limit when absent.
    pub max_steps: Option<u32>,
}

/// Why a session could not start.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The model's settings are not usable.
    #[error(transparent)]
    Model(#[from] ModelError),
    /// The parts do not fit together, or the store refused the new log.
    #[error(transparent)]
    Build(#[from] BuildError),
    /// A session can only be resumed from files.
    #[error("resuming a session needs the `store` folder it was logged in")]
    NoStore,
}

/// Why a turn was not started.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// A turn of the session is running already.
    #[error("a turn of this session is still running")]
    Busy,
    /// The session has a turn that was cut short, which has to be finished before a new one.
    #[error("this session has an unfinished turn: finish it first")]
    Unfinished,
    /// There is no cut-short turn to finish.
    #[error("this session has no unfinished turn")]
    NothingToFinish,
}

/// There is no running turn to join.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("no turn of this session is running")]
pub struct NoTurn;

struct Command {
    /// The op that starts the turn; none to finish the open one.
    op: Option<Op>,
    turn: Running,
}

/// A running session. Dropping it interrupts its turn; the task then lets the turn end in the log and stops.
#[derive(Debug)]
pub struct Session {
    id: SessionId,
    commands: mpsc::UnboundedSender<Command>,
    handle: Handle,
    current: Mutex<Option<Arc<Turn>>>,
    /// Whether the log has an open turn that no command finishes yet.
    unfinished: Arc<AtomicBool>,
}

impl Session {
    /// Starts a new session with `tools`, in the order given. Its task runs on the current tokio runtime.
    ///
    /// `approver` answers when a permission rule says to ask; without one every such call is denied.
    ///
    /// # Errors
    /// [`StartError`].
    pub async fn start(
        config: SessionConfig,
        tools: Vec<Box<dyn Tool>>,
        approver: Option<Arc<dyn Approver>>,
    ) -> Result<Self, StartError> {
        Self::open(config, None, tools, approver).await
    }

    /// Goes on with the session `id` from the store. `config` and `tools` must be those it was started with. A turn
    /// that was cut short is [`unfinished`](Self::unfinished).
    ///
    /// # Errors
    /// [`StartError`], also when the session is unknown or still open elsewhere.
    pub async fn resume(
        config: SessionConfig,
        id: SessionId,
        tools: Vec<Box<dyn Tool>>,
        approver: Option<Arc<dyn Approver>>,
    ) -> Result<Self, StartError> {
        if config.store.is_none() {
            return Err(StartError::NoStore);
        }
        Self::open(config, Some(id), tools, approver).await
    }

    async fn open(
        config: SessionConfig,
        stored: Option<SessionId>,
        tools: Vec<Box<dyn Tool>>,
        approver: Option<Arc<dyn Approver>>,
    ) -> Result<Self, StartError> {
        let caller = config.model.caller()?;
        let mut limits = Limits::default();
        if let Some(steps) = config.max_steps {
            limits.max_steps = steps;
        }
        let host = match approver {
            Some(_) => Host::ByOp(AskByOp),
            None => Host::Deny(DenyAsks),
        };
        let mut builder = AgentBuilder::new(caller, config.system)
            .permissions(host)
            .mode(config.mode)
            .limits(limits);
        for tool in tools {
            builder = builder.tool(Boxed(tool));
        }
        match config.store {
            Some(root) => {
                let store = JsonlStore::new(root);
                if let Some(id) = stored {
                    // The agent's own load would read a session that is open elsewhere, and its first turn would fail.
                    let opened = store.open(id).await;
                    opened.map_err(|e| BuildError::from(DriverError::from(e)))?;
                }
                begin(builder.store(store), stored, approver).await
            }
            None => begin(builder, stored, approver).await,
        }
    }

    /// The session's id.
    pub fn id(&self) -> SessionId {
        self.id
    }

    /// Starts a turn with the user's `text`. The turn runs whether or not its events are read.
    ///
    /// After [`abandon`](Self::abandon) the next turn may be started at once: it waits for the abandoned one to end.
    ///
    /// # Errors
    /// [`Refused`] while another turn runs, or while one is [`unfinished`](Self::unfinished).
    pub fn run(&self, text: &str) -> Result<Arc<Turn>, Refused> {
        self.command(Some(Op::UserMessage {
            content: RawJson::string(text),
        }))
    }

    /// Finishes the turn that was cut short: its events go on from where the log stops, after a new `turn_started`.
    ///
    /// # Errors
    /// [`Refused`] while another turn runs, or when no turn is unfinished.
    pub fn finish(&self) -> Result<Arc<Turn>, Refused> {
        self.command(None)
    }

    /// Whether the session has a turn that was cut short and that [`finish`](Self::finish) has not taken up.
    #[must_use]
    pub fn unfinished(&self) -> bool {
        self.unfinished.load(Ordering::Acquire)
    }

    fn refused(&self, current: Option<&Turn>, finish: bool) -> Option<Refused> {
        if current.is_some_and(runs) {
            return Some(Refused::Busy);
        }
        match (self.unfinished(), finish) {
            (true, false) => Some(Refused::Unfinished),
            (false, true) => Some(Refused::NothingToFinish),
            _ => None,
        }
    }

    fn command(&self, op: Option<Op>) -> Result<Arc<Turn>, Refused> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(refused) = self.refused(current.as_deref(), op.is_none()) {
            return Err(refused);
        }
        if op.is_none() {
            self.unfinished.store(false, Ordering::Release);
        }
        let turn = Arc::new(Turn::default());
        *current = Some(Arc::clone(&turn));
        // If the task is gone the command comes back and its drop ends the turn with an error.
        drop(self.commands.send(Command {
            op,
            turn: Running(Arc::clone(&turn)),
        }));
        Ok(turn)
    }

    /// Adds the user's `text` to the current turn, at its next model call. Text that comes after the turn's last model
    /// call is in the end's `unsent`, or joins the next turn if the turn was just ending. Text for a turn that ends
    /// before it opens (its end is an error) is dropped.
    ///
    /// # Errors
    /// [`NoTurn`] when none is running, or its reader [abandoned](Self::abandon) it.
    pub fn steer(&self, text: &str) -> Result<(), NoTurn> {
        let op = Op::Steer {
            content: RawJson::string(text),
        };
        let sent = self.turn().is_some_and(|turn| {
            turn.steer(op, |op| {
                self.handle.send(op);
            })
        });
        if sent { Ok(()) } else { Err(NoTurn) }
    }

    /// Asks the running turn to stop. It still ends with a `done` event, and its log is whole.
    pub fn interrupt(&self) {
        if let Some(turn) = self.turn() {
            self.stop(&turn, false);
        }
    }

    /// Interrupts `turn` for a reader that goes away: no more events are kept for it. A turn that is not this
    /// session's current one is left alone.
    pub fn abandon(&self, turn: &Turn) {
        // Held until the interrupt is sent, so that it cannot reach a turn started meanwhile.
        let current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if current
            .as_ref()
            .is_some_and(|t| std::ptr::eq(Arc::as_ptr(t), turn))
        {
            self.stop(turn, true);
        }
    }

    fn stop(&self, turn: &Turn, abandon: bool) {
        turn.interrupt(abandon, || {
            self.handle.send(Op::Interrupt);
        });
    }

    fn turn(&self) -> Option<Arc<Turn>> {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(turn) = self.turn() {
            self.abandon(&turn);
        }
    }
}

async fn begin<S: LogStore + 'static>(
    builder: AgentBuilder<Caller, ToolSet, S, Host>,
    stored: Option<SessionId>,
    approver: Option<Arc<dyn Approver>>,
) -> Result<Session, StartError> {
    let (agent, handle) = match stored {
        Some(id) => builder.resume(id).await?,
        None => builder.build().await?,
    };
    let unfinished = Arc::new(AtomicBool::new(agent.in_turn()));
    let (commands, inbox) = mpsc::unbounded_channel();
    let session = Session {
        id: agent.session(),
        commands,
        handle: handle.clone(),
        current: Mutex::new(None),
        unfinished: Arc::clone(&unfinished),
    };
    tokio::spawn(serve(agent, handle, inbox, approver, unfinished));
    Ok(session)
}

/// Runs the session's turns one after another until the [`Session`] is dropped.
async fn serve<C, T, S, P>(
    mut agent: Agent<C, T, S, P>,
    handle: Handle,
    mut inbox: mpsc::UnboundedReceiver<Command>,
    approver: Option<Arc<dyn Approver>>,
    unfinished: Arc<AtomicBool>,
) where
    C: ModelCaller,
    T: Toolbox,
    S: LogStore,
    P: PermissionHost,
{
    while let Some(Command { op, turn }) = inbox.recv().await {
        // An abandoned finish still runs: its turn is open in the log, and the interrupt closes it there.
        if op.is_some() && turn.0.abandoned() {
            turn.end(Err(TurnError("abandoned before it started".to_owned())));
            continue;
        }
        let shared = Arc::clone(&turn.0);
        let asks = approver
            .as_ref()
            .map(|a| Asks::start(Arc::clone(a), handle.clone(), Arc::clone(&shared)));
        let mut on_event = |event| {
            // The driver drops an interrupt that came before the turn, so it is sent again once the turn is open.
            if matches!(event, Event::TurnStarted { .. }) {
                shared.open(|op| {
                    handle.send(op);
                });
            }
            if let (
                Some(asks),
                Event::PermissionAsked {
                    call, tool, input, ..
                },
            ) = (&asks, &event)
            {
                asks.ask(call.clone(), tool.clone(), input.clone());
            }
            shared.push(event);
        };
        let end = match op {
            Some(op) => agent
                .run_turn(op, &mut on_event)
                .await
                .map_err(|e| TurnError(e.to_string())),
            None => match agent.continue_turn(&mut on_event).await {
                Ok(Some(end)) => Ok(end),
                Ok(None) => Err(TurnError(Refused::NothingToFinish.to_string())),
                Err(e) => Err(TurnError(e.to_string())),
            },
        };
        // Before the end is seen: whoever sees it may start the next turn at once.
        unfinished.store(agent.in_turn(), Ordering::Release);
        turn.end(end);
    }
}

/// `ToolSet::add` takes a sized tool. A panic in a call is a result the model reads: it would end the session's task.
struct Boxed(Box<dyn Tool>);

impl Tool for Boxed {
    fn spec(&self) -> sarathi::tools::ToolSpec {
        self.0.spec()
    }

    fn subject(&self, input: &serde_json::Value) -> Option<String> {
        self.0.subject(input)
    }

    fn call<'a>(
        &'a self,
        input: &'a serde_json::Value,
        cx: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        caught(async move { self.0.call(input, cx).await })
    }
}

/// `call` with a panic turned into an error. Its text stays out: it is for the author, and the panic hook printed it.
fn caught<'a>(
    call: impl Future<Output = Result<String, String>> + Send + 'a,
) -> BoxFuture<'a, Result<String, String>> {
    let mut call = Box::pin(call);
    Box::pin(poll_fn(move |cx| {
        // A call that panicked is not polled again.
        catch_unwind(AssertUnwindSafe(|| call.as_mut().poll(cx)))
            .unwrap_or_else(|_| Poll::Ready(Err("the tool failed: it panicked".to_owned())))
    }))
}

fn runs(turn: &Turn) -> bool {
    !turn.ended() && !turn.abandoned()
}
