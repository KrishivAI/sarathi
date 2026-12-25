// SPDX-License-Identifier: Apache-2.0
//! `Agent`, `Session` and `Turn`.

use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use sarathi::agent::TurnEnd;
use sarathi::protocol::{Event, Outcome, SessionId};
use sarathi::tools::Mode;
use sarathi_binding::{Approver, Next, Refused, SessionConfig, event_json};

use crate::async_turn::{AsyncTurn, running_loop};
use crate::call::{Callable, Link, Origin, Release};
use crate::errors::{SarathiError, SessionBusy, TurnError};
use crate::host::AnyTool;
use crate::models::Model;
use crate::permit::{self, Permit};
use crate::runtime;
use crate::tool::{foreign, from_json, is_foreign};

/// How long the waiting thread sleeps between two looks for a signal (Ctrl-C).
const SIGNAL_CHECK: Duration = Duration::from_millis(100);

/// A model, a system prompt and tools: what sessions are started from.
#[pyclass(frozen, module = "sarathi")]
pub(crate) struct Agent {
    config: SessionConfig,
    tools: Vec<AnyTool>,
    permissions: Option<Arc<Callable>>,
}

#[pymethods]
impl Agent {
    #[new]
    #[pyo3(signature = (*, model, system, tools = Vec::new(), store = None, mode = "default", max_steps = None, permissions = None))]
    fn new(
        model: &Bound<'_, PyAny>,
        system: String,
        tools: Vec<Bound<'_, PyAny>>,
        store: Option<PathBuf>,
        mode: &str,
        max_steps: Option<u32>,
        permissions: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let Ok(model) = model.cast::<Model>() else {
            if is_foreign(model, &["Model", "Anthropic", "OpenAI", "ScriptedModel"])? {
                return Err(foreign("model"));
            }
            return Err(PyTypeError::new_err(format!(
                "`model` must be a model such as `Anthropic`, not {}",
                model.get_type().name()?
            )));
        };
        let mode = match mode {
            "default" => Mode::Default,
            "accept_edits" => Mode::AcceptEdits,
            "plan" => Mode::Plan,
            "bypass" => Mode::Bypass,
            other => {
                return Err(PyValueError::new_err(format!(
                    "mode {other:?} is not one of default, accept_edits, plan, bypass"
                )));
            }
        };
        let tools = AnyTool::list(&tools)?;
        for (at, tool) in tools.iter().enumerate() {
            if tools[..at].iter().any(|t| t.name() == tool.name()) {
                return Err(PyValueError::new_err(format!(
                    "two tools are named `{}`",
                    tool.name()
                )));
            }
        }
        let permissions = permissions.as_ref().map(permit::callable).transpose()?;
        Ok(Self {
            config: SessionConfig {
                model: model.get().model.clone(),
                system,
                store,
                mode,
                max_steps,
            },
            tools,
            permissions: permissions.map(Arc::new),
        })
    }

    /// Starts a new session.
    fn session(&self, py: Python<'_>) -> PyResult<Session> {
        self.open(py, None)
    }

    /// Goes on with a stored session. The agent must have the system prompt, tools, model and `store` the session was
    /// started with. If `unfinished` is true, call `finish()` before the next turn.
    fn resume(&self, py: Python<'_>, session_id: &str) -> PyResult<Session> {
        let id =
            SessionId::from_str(session_id).map_err(|e| PyValueError::new_err(e.to_string()))?;
        self.open(py, Some(id))
    }
}

impl Agent {
    fn open(&self, py: Python<'_>, stored: Option<SessionId>) -> PyResult<Session> {
        let runtime = runtime::get(py)?;
        let link = Arc::new(Link::default());
        let tools = self.tools.iter().map(|t| t.bind(&link)).collect();
        let approver = self.permissions.as_ref().map(|callable| {
            Arc::new(Permit {
                callable: Arc::clone(callable),
                link: Arc::clone(&link),
                _release: Release,
            }) as Arc<dyn Approver>
        });
        let config = self.config.clone();
        let open = async move {
            match stored {
                Some(id) => sarathi_binding::Session::resume(config, id, tools, approver).await,
                None => sarathi_binding::Session::start(config, tools, approver).await,
            }
        };
        let session = py
            .detach(|| runtime.block_on(open))
            .map_err(|e| SarathiError::new_err(e.to_string()))?;
        let session = Arc::new(session);
        // The link is new, so this cannot be set already.
        let _ = link.session.set(Arc::downgrade(&session));
        Ok(Session { session, link })
    }
}

/// A conversation. One turn runs at a time.
///
/// Python's garbage collector does not see the tools a session holds. A tool that refers to its own session keeps
/// both alive until the process ends; let it hold a `weakref.ref` of the session instead.
#[pyclass(frozen, module = "sarathi")]
pub(crate) struct Session {
    session: Arc<sarathi_binding::Session>,
    link: Arc<Link>,
}

#[pymethods]
impl Session {
    /// The session's id.
    #[getter]
    fn id(&self) -> String {
        self.session.id().to_string()
    }

    /// Starts a turn and returns the iterator of its events. Closing or dropping the iterator interrupts the turn.
    fn run(&self, py: Python<'_>, text: &str) -> PyResult<Turn> {
        Ok(Turn(self.start(py, Some(text), None)?))
    }

    /// Starts a turn and returns the async iterator of its events. `async` tools run on the caller's event loop.
    /// Closing or dropping the iterator interrupts the turn.
    fn run_async(&self, py: Python<'_>, text: &str) -> PyResult<AsyncTurn> {
        let event_loop = running_loop(py)?;
        let held = self.start(py, Some(text), Some(&event_loop))?;
        Ok(AsyncTurn::new(held, event_loop))
    }

    /// Whether a turn was cut short, by the end of the process that ran it, and `finish` has not taken it up.
    #[getter]
    fn unfinished(&self) -> bool {
        self.session.unfinished()
    }

    /// Finishes the turn that was cut short and returns the iterator of its events, like `run`.
    fn finish(&self, py: Python<'_>) -> PyResult<Turn> {
        Ok(Turn(self.start(py, None, None)?))
    }

    /// Finishes the turn that was cut short and returns the async iterator of its events, like `run_async`.
    fn finish_async(&self, py: Python<'_>) -> PyResult<AsyncTurn> {
        let event_loop = running_loop(py)?;
        let held = self.start(py, None, Some(&event_loop))?;
        Ok(AsyncTurn::new(held, event_loop))
    }

    /// Runs a turn and returns its reply. Raises `TurnError` if the turn does not finish.
    fn ask(&self, py: Python<'_>, text: &str) -> PyResult<String> {
        let turn = self.run(py, text)?;
        let mut detail = None;
        while let Some(event) = turn.next(py)? {
            if let Event::Error { detail: said, .. } = event {
                detail = Some(said);
            }
        }
        let end = turn
            .0
            .end()?
            .ok_or_else(|| SarathiError::new_err("the turn has no end"))?;
        if end.outcome == Outcome::Finished {
            return Ok(end.reply.map(String::from).unwrap_or_default());
        }
        let outcome = name(end.outcome)?;
        let detail = detail.map(|d| format!(": {d}")).unwrap_or_default();
        let error = TurnError::new_err(format!("the turn ended as {outcome}{detail}"));
        error.value(py).setattr("outcome", outcome)?;
        Err(error)
    }

    /// Adds a message to the running turn.
    fn steer(&self, text: &str) -> PyResult<()> {
        let sent = self.session.steer(text);
        sent.map_err(|e| SarathiError::new_err(e.to_string()))
    }

    /// Asks the running turn to stop; it ends with the outcome `interrupted`. Does nothing when none is running.
    fn interrupt(&self) {
        self.session.interrupt();
    }

    fn __repr__(&self) -> String {
        format!("<sarathi.Session {}>", self.session.id())
    }
}

impl Session {
    fn start(
        &self,
        py: Python<'_>,
        text: Option<&str>,
        event_loop: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Held> {
        runtime::get(py)?;
        let (turn, origin) = self
            .link
            .start(py, event_loop, || match text {
                Some(text) => self.session.run(text),
                None => self.session.finish(),
            })?
            .map_err(refused)?;
        let held = Held {
            turn,
            session: Arc::clone(&self.session),
            _origin: origin,
            closed: AtomicBool::new(false),
        };
        runtime::watch(py, &held.session, &held.turn)?;
        Ok(held)
    }
}

fn refused(why: Refused) -> PyErr {
    match why {
        Refused::Busy => SessionBusy::new_err(why.to_string()),
        _ => SarathiError::new_err(why.to_string()),
    }
}

/// A turn as its iterator holds it: dropping it interrupts the turn.
pub(crate) struct Held {
    pub(crate) turn: Arc<sarathi_binding::Turn>,
    /// Keeps the session of `agent.session().run(...)` alive.
    session: Arc<sarathi_binding::Session>,
    /// Where its callbacks run; the session's link to it is weak.
    _origin: Arc<Origin>,
    closed: AtomicBool,
}

impl Held {
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        self.session.abandon(&self.turn);
    }

    pub(crate) fn outcome(&self) -> PyResult<Option<String>> {
        self.end()?.map(|end| name(end.outcome)).transpose()
    }

    pub(crate) fn reply(&self) -> PyResult<Option<String>> {
        Ok(self.end()?.and_then(|end| end.reply).map(String::from))
    }

    pub(crate) fn unsent<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        let unsent = self.end()?.map(|end| end.unsent).unwrap_or_default();
        unsent.iter().map(|m| from_json(py, m.as_str())).collect()
    }

    fn end(&self) -> PyResult<Option<TurnEnd>> {
        let end = self.turn.end().transpose();
        end.map_err(|e| SarathiError::new_err(e.to_string()))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.session.abandon(&self.turn);
    }
}

/// An event as Python reads it.
pub(crate) fn to_dict<'py>(py: Python<'py>, event: &Event) -> PyResult<Bound<'py, PyAny>> {
    let text = event_json(event).map_err(|e| SarathiError::new_err(e.to_string()))?;
    from_json(py, &text)
}

/// A running turn: an iterator of its events, each a `dict` with its name under `"type"`.
#[pyclass(frozen, module = "sarathi")]
pub(crate) struct Turn(Held);

#[pymethods]
impl Turn {
    fn __iter__(this: PyRef<'_, Self>) -> PyRef<'_, Self> {
        this
    }

    fn __next__<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.next(py)?.map(|event| to_dict(py, &event)).transpose()
    }

    /// Interrupts the turn if it is running and drops its events. Does not wait.
    fn close(&self) {
        self.0.close();
    }

    /// How the turn ended, or `None` while it runs.
    #[getter]
    fn outcome(&self) -> PyResult<Option<String>> {
        self.0.outcome()
    }

    /// The final text, or `None` while the turn runs or if it has none.
    #[getter]
    fn reply(&self) -> PyResult<Option<String>> {
        self.0.reply()
    }

    /// The `steer` messages the model did not see.
    #[getter]
    fn unsent<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        self.0.unsent(py)
    }
}

impl Turn {
    /// The next event, or `None` at the end. A signal's exception (Ctrl-C) interrupts the turn and is raised once the
    /// turn has ended in the log; a second one is raised at once.
    fn next(&self, py: Python<'_>) -> PyResult<Option<Event>> {
        let mut raised: Option<PyErr> = None;
        while !self.0.closed.load(Ordering::Relaxed) {
            // Before each event, so that a turn whose events never pause is interrupted too.
            if let Err(error) = py.check_signals() {
                if raised.is_some() {
                    return Err(error);
                }
                self.0.session.interrupt();
                raised = Some(error);
            }
            match py.detach(|| self.0.turn.wait(SIGNAL_CHECK)) {
                Next::Event(event) if raised.is_none() => return Ok(Some(event)),
                Next::Event(_) => {}
                Next::End(end) => {
                    if let Some(error) = raised {
                        return Err(error);
                    }
                    end.map_err(|e| SarathiError::new_err(e.to_string()))?;
                    return Ok(None);
                }
                Next::Waiting => {}
            }
        }
        raised.map_or(Ok(None), Err)
    }
}

/// The outcome's name, as events give it.
fn name(outcome: Outcome) -> PyResult<String> {
    let value = serde_json::to_value(outcome).map_err(|e| SarathiError::new_err(e.to_string()))?;
    Ok(value.as_str().unwrap_or("unknown").to_owned())
}
