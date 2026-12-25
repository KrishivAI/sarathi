// SPDX-License-Identifier: Apache-2.0
//! A session as an actor: a task owns the driver, the binding holds a [`Session`].

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use sarathi::agent::driver::{AskByOp, DenyAsks, Handle, ModelCaller, PermissionHost};
use sarathi::protocol::{Event, Op, RawJson, SessionId};
use sarathi::session_log::{JsonlStore, LogStore};
use sarathi::tools::{CallContext, Mode, Tool, ToolSet, Toolbox};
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
}

/// A turn of the session is running already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a turn of this session is still running")]
pub struct Busy;

/// There is no running turn to join.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("no turn of this session is running")]
pub struct NoTurn;

struct Command {
    op: Op,
    turn: Running,
}

/// A running session. Dropping it interrupts its turn; the task then lets the turn end in the log and stops.
#[derive(Debug)]
pub struct Session {
    id: SessionId,
    commands: mpsc::UnboundedSender<Command>,
    handle: Handle,
    current: Mutex<Option<Arc<Turn>>>,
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
            Some(root) => begin(builder.store(JsonlStore::new(root)), approver).await,
            None => begin(builder, approver).await,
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
    /// [`Busy`] while another turn runs.
    pub fn run(&self, text: &str) -> Result<Arc<Turn>, Busy> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if current.as_deref().is_some_and(runs) {
            return Err(Busy);
        }
        let turn = Arc::new(Turn::default());
        *current = Some(Arc::clone(&turn));
        // If the task is gone the command comes back and its drop ends the turn with an error.
        drop(self.commands.send(Command {
            op: Op::UserMessage {
                content: RawJson::string(text),
            },
            turn: Running(Arc::clone(&turn)),
        }));
        Ok(turn)
    }

    /// Adds the user's `text` to the current turn, at its next model call. Text that comes after the turn's last model
    /// call is in the end's `unsent`, or joins the next turn if the turn was just ending. Text for a turn that ends
    /// before it opens (its end is an error) is dropped.
    ///
    /// # Errors
    /// [`NoTurn`] when none is running.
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
    approver: Option<Arc<dyn Approver>>,
) -> Result<Session, StartError> {
    let (agent, handle) = builder.build().await?;
    let (commands, inbox) = mpsc::unbounded_channel();
    let session = Session {
        id: agent.session(),
        commands,
        handle: handle.clone(),
        current: Mutex::new(None),
    };
    tokio::spawn(serve(agent, handle, inbox, approver));
    Ok(session)
}

/// Runs the session's turns one after another until the [`Session`] is dropped.
async fn serve<C, T, S, P>(
    mut agent: Agent<C, T, S, P>,
    handle: Handle,
    mut inbox: mpsc::UnboundedReceiver<Command>,
    approver: Option<Arc<dyn Approver>>,
) where
    C: ModelCaller,
    T: Toolbox,
    S: LogStore,
    P: PermissionHost,
{
    while let Some(Command { op, turn }) = inbox.recv().await {
        if turn.0.abandoned() {
            turn.end(Err(TurnError("abandoned before it started".to_owned())));
            continue;
        }
        let shared = Arc::clone(&turn.0);
        let asks = approver
            .as_ref()
            .map(|a| Asks::start(Arc::clone(a), handle.clone(), Arc::clone(&shared)));
        let end = agent
            .run_turn(op, &mut |event| {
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
            })
            .await;
        turn.end(end.map_err(|e| TurnError(e.to_string())));
    }
}

/// `ToolSet::add` takes a sized tool.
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
    ) -> sarathi::tools::BoxFuture<'a, Result<String, String>> {
        self.0.call(input, cx)
    }
}

fn runs(turn: &Turn) -> bool {
    !turn.ended() && !turn.abandoned()
}
