// SPDX-License-Identifier: Apache-2.0
//! `AsyncTurn`: a turn's events for `async for`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use pyo3::exceptions::{PyRuntimeError, PyStopAsyncIteration, PyStopIteration};
use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyTuple};
use sarathi_binding::Next;

use crate::agent::{Held, to_dict};
use crate::call;
use crate::errors::SarathiError;
use crate::runtime;

/// A running turn: an async iterator of its events, each a `dict` with its name under `"type"`.
#[pyclass(frozen, module = "sarathi")]
pub(crate) struct AsyncTurn {
    held: Held,
    reader: Arc<Reader>,
}

/// The reading side, shared with the task that waits for the next event. It does not keep the `AsyncTurn`, whose drop
/// interrupts the turn.
struct Reader {
    turn: Arc<sarathi_binding::Turn>,
    event_loop: Py<PyAny>,
    /// The future of the `__anext__` that waits. Ended on the loop's thread only.
    pending: Mutex<Option<Py<PyAny>>>,
    /// Whether a task waits for the next event.
    armed: AtomicBool,
    closed: AtomicBool,
}

impl AsyncTurn {
    pub(crate) fn new(held: Held, event_loop: Bound<'_, PyAny>) -> Self {
        let reader = Arc::new(Reader {
            turn: Arc::clone(&held.turn),
            event_loop: event_loop.unbind(),
            pending: Mutex::new(None),
            armed: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        });
        Self { held, reader }
    }
}

#[pymethods]
impl AsyncTurn {
    fn __aiter__(this: PyRef<'_, Self>) -> PyRef<'_, Self> {
        this
    }

    /// Waits for the next event. An event is taken only when it is given, so a cancelled wait loses none.
    fn __anext__(&self) -> Step {
        Step {
            reader: Arc::clone(&self.reader),
            waiter: Mutex::new(None),
        }
    }

    /// Interrupts the turn if it is running and drops its events. Does not wait.
    fn close(&self, py: Python<'_>) -> PyResult<()> {
        self.held.close();
        self.reader.closed.store(true, Ordering::Release);
        let waits = lock(&self.reader.pending).is_some();
        if waits {
            // Fails if the loop is closed, and then nobody waits.
            let _ = self.reader.wake(py);
        }
        Ok(())
    }

    /// `close`, for `contextlib.aclosing`.
    fn aclose<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.close(py)?;
        let future = running_loop(py)?.call_method0("create_future")?;
        future.call_method1("set_result", (py.None(),))?;
        Ok(future)
    }

    /// How the turn ended, or `None` while it runs.
    #[getter]
    fn outcome(&self) -> PyResult<Option<String>> {
        self.held.outcome()
    }

    /// The final text, or `None` while the turn runs or if it has none.
    #[getter]
    fn reply(&self) -> PyResult<Option<String>> {
        self.held.reply()
    }

    /// The `steer` messages the model did not see.
    #[getter]
    fn unsent<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        self.held.unsent(py)
    }
}

/// What `__anext__` returns: the wait for one event.
#[pyclass(frozen, module = "sarathi", name = "_Step")]
pub(crate) struct Step {
    reader: Arc<Reader>,
    /// The iterator of the future it waits on.
    waiter: Mutex<Option<Py<PyAny>>>,
}

#[pymethods]
impl Step {
    fn __await__(this: PyRef<'_, Self>) -> PyRef<'_, Self> {
        this
    }

    fn __iter__(this: PyRef<'_, Self>) -> PyRef<'_, Self> {
        this
    }

    /// Yields a future while there is nothing to give; ends with the event as the value of `StopIteration`.
    fn __next__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let waiter = lock(&self.waiter).take();
        if let Some(waiter) = waiter {
            // The future is done: this ends with its result, or raises if someone cancelled it.
            match waiter.call_method0(py, "__next__") {
                Err(error) if error.is_instance_of::<PyStopIteration>(py) => {}
                Err(error) => return Err(error),
                Ok(_) => return Err(PyRuntimeError::new_err("the wait was resumed too early")),
            }
        }
        if let Some(event) = self.reader.take(py)? {
            return Err(PyStopIteration::new_err((event.unbind(),)));
        }
        let waiter = self.reader.wait(py)?.call_method0("__await__")?;
        let future = waiter.call_method0("__next__")?;
        let old = lock(&self.waiter).replace(waiter.unbind());
        drop(old);
        Ok(future)
    }
}

/// The running asyncio loop; raises `RuntimeError` without one.
pub(crate) fn running_loop(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    py.import("asyncio")?.call_method0("get_running_loop")
}

impl Reader {
    /// The next event, or `None` if it is not there yet. Raises `StopAsyncIteration` at the end.
    fn take<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        if !running_loop(py)?.is(&self.event_loop) {
            return Err(PyRuntimeError::new_err(
                "the turn belongs to another event loop",
            ));
        }
        let waiting = lock(&self.pending).as_ref().map(|f| f.clone_ref(py));
        if let Some(waiting) = waiting
            && !waiting.call_method0(py, "done")?.is_truthy(py)?
        {
            return Err(PyRuntimeError::new_err(
                "another task already waits for the turn's next event",
            ));
        }
        let ended = || PyStopAsyncIteration::new_err(());
        if self.closed.load(Ordering::Acquire) {
            return Err(ended());
        }
        match self.turn.try_next() {
            Next::Waiting => Ok(None),
            Next::Event(event) => to_dict(py, &event).map(Some),
            Next::End(Ok(_)) => Err(ended()),
            Next::End(Err(error)) => Err(SarathiError::new_err(error.to_string())),
        }
    }

    /// A future that is done once there may be something to take.
    fn wait<'py>(self: &Arc<Self>, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let future = self.event_loop.bind(py).call_method0("create_future")?;
        let old = lock(&self.pending).replace(future.clone().unbind());
        drop(old);
        self.arm(py)?;
        Ok(future)
    }

    /// Has [`deliver`](Self::deliver) called on the loop once there is something to give.
    fn arm(self: &Arc<Self>, py: Python<'_>) -> PyResult<()> {
        if self.armed.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let this = Arc::clone(self);
        runtime::get(py)?.spawn(async move {
            this.turn.ready().await;
            // Not on an async thread: attaching can wait long for the GIL.
            tokio::task::spawn_blocking(move || {
                call::attach(move |py| {
                    // Fails if the loop is closed, and then nobody waits.
                    let _ = this.wake(py);
                });
            });
        });
        Ok(())
    }

    /// Schedules [`deliver`](Self::deliver), from any thread.
    fn wake(self: &Arc<Self>, py: Python<'_>) -> PyResult<()> {
        let this = Arc::clone(self);
        let deliver =
            move |args: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| this.deliver(args.py());
        let deliver = PyCFunction::new_closure(py, None, None, deliver)?;
        let event_loop = self.event_loop.bind(py);
        event_loop.call_method1("call_soon_threadsafe", (deliver,))?;
        Ok(())
    }

    /// Ends the wait, on the loop's thread.
    fn deliver(&self, py: Python<'_>) -> PyResult<()> {
        self.armed.store(false, Ordering::Release);
        let future = lock(&self.pending).take();
        if let Some(future) = future
            && !future.call_method0(py, "done")?.is_truthy(py)?
        {
            future.call_method1(py, "set_result", (py.None(),))?;
        }
        Ok(())
    }
}

/// Never held while Python code runs.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
