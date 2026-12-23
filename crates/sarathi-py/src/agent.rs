// SPDX-License-Identifier: Apache-2.0
//! `Agent`, `Session` and `Turn`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use sarathi::agent::TurnEnd;
use sarathi::protocol::{Event, Outcome};
use sarathi::tools::Mode;
use sarathi_binding::{Next, SessionConfig, event_json};

use crate::errors::{SarathiError, SessionBusy, TurnError};
use crate::models::Model;
use crate::runtime;
use crate::tool::{Link, Tool, from_json};

/// How long the waiting thread sleeps between two looks for a signal (Ctrl-C).
const SIGNAL_CHECK: Duration = Duration::from_millis(100);

/// A model, a system prompt and tools: what sessions are started from.
#[pyclass(frozen, module = "sarathi")]
pub(crate) struct Agent {
    config: SessionConfig,
    tools: Vec<Tool>,
}

#[pymethods]
impl Agent {
    #[new]
    #[pyo3(signature = (*, model, system, tools = Vec::new(), store = None, mode = "default", max_steps = None))]
    fn new(
        model: &Bound<'_, Model>,
        system: String,
        tools: Vec<Bound<'_, PyAny>>,
        store: Option<PathBuf>,
        mode: &str,
        max_steps: Option<u32>,
    ) -> PyResult<Self> {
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
        let tools = Tool::list(tools)?;
        for (at, tool) in tools.iter().enumerate() {
            if tools[..at].iter().any(|t| t.name_str() == tool.name_str()) {
                return Err(PyValueError::new_err(format!(
                    "two tools are named `{}`",
                    tool.name_str()
                )));
            }
        }
        Ok(Self {
            config: SessionConfig {
                model: model.get().model.clone(),
                system,
                store,
                mode,
                max_steps,
            },
            tools,
        })
    }

    /// Starts a new session.
    fn session(&self, py: Python<'_>) -> PyResult<Session> {
        let runtime = runtime::get()?;
        let link = Arc::new(Link::default());
        let tools = self.tools.iter().map(|t| t.bind(&link)).collect();
        let start = sarathi_binding::Session::start(self.config.clone(), tools);
        let session = py
            .detach(|| runtime.block_on(start))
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
        runtime::get()?;
        let (turn, context) = self
            .link
            .start(py, || self.session.run(text))?
            .map_err(|e| SessionBusy::new_err(e.to_string()))?;
        Ok(Turn {
            turn,
            _context: context,
            session: Arc::clone(&self.session),
            closed: AtomicBool::new(false),
        })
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

/// A running turn: an iterator of its events, each a `dict` with its name under `"type"`.
#[pyclass(frozen, module = "sarathi")]
pub(crate) struct Turn {
    turn: Arc<sarathi_binding::Turn>,
    /// Keeps the session of `agent.session().run(...)` alive.
    session: Arc<sarathi_binding::Session>,
    /// The context its tools run in; the session's link to it is weak.
    _context: Arc<Py<PyAny>>,
    closed: AtomicBool,
}

#[pymethods]
impl Turn {
    fn __iter__(this: PyRef<'_, Self>) -> PyRef<'_, Self> {
        this
    }

    fn __next__<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        let Some(event) = self.next(py)? else {
            return Ok(None);
        };
        let text = event_json(&event).map_err(|e| SarathiError::new_err(e.to_string()))?;
        from_json(py, &text).map(Some)
    }

    /// Interrupts the turn if it is running and drops its events. Does not wait.
    fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        self.session.abandon(&self.turn);
    }

    /// How the turn ended, or `None` while it runs.
    #[getter]
    fn outcome(&self) -> PyResult<Option<String>> {
        self.end()?.map(|end| name(end.outcome)).transpose()
    }

    /// The final text, or `None` while the turn runs or if it has none.
    #[getter]
    fn reply(&self) -> PyResult<Option<String>> {
        Ok(self.end()?.and_then(|end| end.reply).map(String::from))
    }

    /// The `steer` messages the model did not see.
    #[getter]
    fn unsent<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        let unsent = self.end()?.map(|end| end.unsent).unwrap_or_default();
        unsent.iter().map(|m| from_json(py, m.as_str())).collect()
    }
}

impl Turn {
    /// The next event, or `None` at the end. A signal's exception (Ctrl-C) interrupts the turn and is raised once the
    /// turn has ended in the log; a second one is raised at once.
    fn next(&self, py: Python<'_>) -> PyResult<Option<Event>> {
        let mut raised: Option<PyErr> = None;
        while !self.closed.load(Ordering::Relaxed) {
            // Before each event, so that a turn whose events never pause is interrupted too.
            if let Err(error) = py.check_signals() {
                if raised.is_some() {
                    return Err(error);
                }
                self.session.interrupt();
                raised = Some(error);
            }
            match py.detach(|| self.turn.wait(SIGNAL_CHECK)) {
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

    fn end(&self) -> PyResult<Option<TurnEnd>> {
        let end = self.turn.end().transpose();
        end.map_err(|e| SarathiError::new_err(e.to_string()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.session.abandon(&self.turn);
    }
}

/// The outcome's name, as events give it.
fn name(outcome: Outcome) -> PyResult<String> {
    let value = serde_json::to_value(outcome).map_err(|e| SarathiError::new_err(e.to_string()))?;
    Ok(value.as_str().unwrap_or("unknown").to_owned())
}
