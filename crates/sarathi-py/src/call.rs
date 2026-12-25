// SPDX-License-Identifier: Apache-2.0
//! Calls of Python functions from the runtime.
//!
//! A plain function runs on a Python thread of its own. An `async` one runs as a task of the event loop that
//! `run_async` was called on, or of a loop on such a thread when the turn was started with `run`.
//!
//! Before 3.14, Python ends a thread that wants the GIL while the interpreter is taken down by unwinding its stack.
//! Rust frames on that stack would then drop Python objects without the GIL, and the process would crash. So the
//! author's code, which may still run at exit, is called by `call.py` with no Rust frame below it, and the exit waits
//! for every [`Section`] in which Rust calls Python.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use pyo3::exceptions::asyncio::CancelledError;
use pyo3::ffi::c_str;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyCFunction, PyDict, PyTuple};
use sarathi::tools::StopSignal;
use sarathi_binding::Session;
use tokio::sync::oneshot;

/// The calls that have a thread, for the wait at exit.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn any_running() -> bool {
    RUNNING.load(Ordering::Acquire) > 0
}

/// Counts one call while it lives.
struct Counted;

impl Counted {
    fn new() -> Self {
        RUNNING.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The threads in a [`Section`].
static SECTIONS: AtomicUsize = AtomicUsize::new(0);

/// Set at exit: no new [`Section`].
static CLOSED: AtomicBool = AtomicBool::new(false);

/// A stretch of Rust that calls Python on a thread of ours. The exit waits for its end.
struct Section;

impl Section {
    /// `None` once the interpreter is exiting: Python must not be called any more.
    fn enter() -> Option<Self> {
        // Counted before the look at `CLOSED`, so that `close` misses no section that did not see it.
        SECTIONS.fetch_add(1, Ordering::SeqCst);
        let section = Self;
        (!CLOSED.load(Ordering::SeqCst)).then_some(section)
    }
}

impl Drop for Section {
    fn drop(&mut self) {
        SECTIONS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Runs `work` attached to Python, or not at all once the interpreter is exiting. For threads of the runtime.
pub(crate) fn attach(work: impl FnOnce(Python<'_>)) {
    if let Some(_section) = Section::enter() {
        Python::try_attach(work);
    }
}

/// Lets no thread of ours call Python from Rust any more, and waits for those that do. Called detached.
pub(crate) fn close() {
    CLOSED.store(true, Ordering::SeqCst);
    while SECTIONS.load(Ordering::SeqCst) > 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// `call.py`.
fn helper(py: Python<'_>) -> PyResult<&Bound<'_, PyModule>> {
    static HELPER: PyOnceLock<Py<PyModule>> = PyOnceLock::new();
    let new = || {
        let code = c_str!(include_str!("call.py"));
        PyModule::from_code(py, code, c"sarathi/call.py", c"sarathi._call").map(Bound::unbind)
    };
    HELPER.get_or_try_init(py, new).map(|m| m.bind(py))
}

/// `run` as a Python function to be called once. What it owns goes with the call: PyO3 drops a closure as if detached,
/// and the objects in it would wait for the next attach.
fn once<'py, F>(py: Python<'py>, run: F) -> PyResult<Bound<'py, PyCFunction>>
where
    F: FnOnce(&Bound<'_, PyTuple>) -> PyResult<Option<Py<PyAny>>> + Send + 'static,
{
    let run = Mutex::new(Some(run));
    let call = move |args: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| {
        let Some(_section) = Section::enter() else {
            return Ok(None);
        };
        let run = lock(&run).take();
        run.map_or(Ok(None), |run| run(args))
    };
    PyCFunction::new_closure(py, None, None, call)
}

/// What a session's callbacks share with it.
#[derive(Default)]
pub(crate) struct Link {
    /// Set once the session has started; weak, because the session holds its tools.
    pub(crate) session: OnceLock<Weak<Session>>,
    /// Where the last turn was started. Weak, because a context can hold the session: the turn's handle owns it.
    origin: Mutex<Weak<Origin>>,
}

/// Where a turn was started. Its callbacks run there for as long as this is kept.
pub(crate) struct Origin {
    /// The caller's `contextvars` context.
    context: Py<PyAny>,
    /// The caller's event loop, if it goes on while the turn runs.
    event_loop: Option<Py<PyAny>>,
}

impl Link {
    /// Starts a turn with `run`. Its callbacks run in the caller's context, and on `event_loop` for `run_async`.
    pub(crate) fn start<T, E>(
        &self,
        py: Python<'_>,
        event_loop: Option<&Bound<'_, PyAny>>,
        run: impl FnOnce() -> Result<T, E>,
    ) -> PyResult<Result<(T, Arc<Origin>), E>> {
        let origin = Arc::new(Origin {
            context: copy_context(py)?.unbind(),
            event_loop: event_loop.map(|l| l.clone().unbind()),
        });
        // Locked until the turn has started, so that its first callback waits for the origin. A turn that is refused
        // leaves the origin of the running one.
        let mut current = lock(&self.origin);
        let started = run();
        if started.is_ok() {
            *current = Arc::downgrade(&origin);
        }
        drop(current);
        Ok(started.map(|turn| (turn, origin)))
    }

    /// A copy of the caller's context in which `cancelled()` reads `stop`, and the caller's loop.
    ///
    /// Raises `CancelledError` if the turn was stopped, or its handle is gone, before the call began.
    fn origin<'py>(
        &self,
        py: Python<'py>,
        stop: &StopSignal,
    ) -> PyResult<(Bound<'py, PyAny>, Option<Bound<'py, PyAny>>)> {
        // Used after the lock: this may be the last owner, and dropping a context can run Python code.
        let origin = lock(&self.origin).upgrade();
        // Looked at second: the origin can be a later turn's only once this one was stopped.
        let origin = origin.filter(|_| !stop.is_stopped());
        let origin = origin.ok_or_else(|| CancelledError::new_err(()))?;
        let context = origin.context.bind(py).call_method0("copy")?;
        let set = stop_var(py)?.getattr("set")?;
        context.call_method1("run", (set, Stop(stop.clone())))?;
        let event_loop = origin.event_loop.as_ref().map(|l| l.bind(py).clone());
        Ok((context, event_loop))
    }

    pub(crate) fn interrupt(&self) {
        if let Some(session) = self.session.get().and_then(Weak::upgrade) {
            session.interrupt();
        }
    }
}

fn copy_context(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    py.import("contextvars")?.call_method0("copy_context")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The value of the context variable behind `cancelled()`.
#[pyclass(frozen, module = "sarathi", name = "_Stop")]
struct Stop(StopSignal);

fn stop_var(py: Python<'_>) -> PyResult<&Bound<'_, PyAny>> {
    static VAR: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
    let new = || -> PyResult<_> {
        let class = py.import("contextvars")?.getattr("ContextVar")?;
        Ok(class.call1(("sarathi_stop",))?.unbind())
    };
    VAR.get_or_try_init(py, new).map(|v| v.bind(py))
}

/// Whether the turn that called this tool was interrupted: a long tool that is not `async` asks now and then, and
/// returns early. `False` outside a tool.
#[pyfunction]
pub(crate) fn cancelled(py: Python<'_>) -> PyResult<bool> {
    let stop = stop_var(py)?.call_method1("get", (py.None(),))?;
    Ok(stop
        .cast::<Stop>()
        .is_ok_and(|stop| stop.get().0.is_stopped()))
}

/// A function of the author's.
pub(crate) struct Callable {
    pub(crate) function: Py<PyAny>,
    pub(crate) is_async: bool,
}

/// The positional and keyword arguments of a call.
pub(crate) type Args<'py> = (Vec<Bound<'py, PyAny>>, Option<Bound<'py, PyDict>>);

/// One call: its function, its arguments and what becomes of its result.
pub(crate) trait Job: Send + Sync + 'static {
    type Out: Send + 'static;

    fn callable(&self) -> &Callable;

    fn args<'py>(&self, py: Python<'py>) -> PyResult<Args<'py>>;

    /// Turns the function's result into Rust's. The exception is `CancelledError` after a cancel.
    fn done(&self, py: Python<'_>, result: PyResult<Bound<'_, PyAny>>) -> Self::Out;
}

/// Calls the function in a copy of the caller's context. `None` if it went away without a result.
///
/// When `stop` fires, or the future is dropped, an `async` function's task is cancelled; a plain one can only look
/// at `cancelled()`.
pub(crate) async fn call<J: Job>(job: J, link: Arc<Link>, stop: StopSignal) -> Option<J::Out> {
    let (send, mut receive) = oneshot::channel();
    let task = Arc::new(TaskSlot::default());
    let guard = CancelOnDrop(Arc::clone(&task));
    let work = Arc::new(Work {
        job,
        send: Mutex::new(Some(send)),
        task,
        stop: stop.clone(),
    });
    let counted = Counted::new();
    // Not on an async thread: attaching can wait long for the GIL.
    tokio::task::spawn_blocking(move || {
        attach(move |py| {
            work.begin(py, &link, counted);
            // Here, not with the closure: dropped detached, their objects would wait for the next attach.
            drop((work, link));
        });
    });
    tokio::select! {
        biased;
        out = &mut receive => return out.ok(),
        () = stop.stopped() => guard.0.cancel(),
    }
    receive.await.ok()
}

/// The asyncio task of a call, once it has one.
#[derive(Default)]
struct TaskSlot {
    cancelled: AtomicBool,
    task: Mutex<Option<(Py<PyAny>, Py<PyAny>)>>,
}

impl TaskSlot {
    /// Keeps the task for [`cancel`](Self::cancel), or cancels it if that came first. Runs on the loop's thread.
    fn hold(&self, event_loop: &Bound<'_, PyAny>, task: &Bound<'_, PyAny>) -> PyResult<()> {
        let held = (event_loop.clone().unbind(), task.clone().unbind());
        *lock(&self.task) = Some(held);
        if self.cancelled.load(Ordering::SeqCst) {
            // Whoever takes the task cancels it: asyncio counts the requests.
            let held = lock(&self.task).take();
            if held.is_some() {
                task.call_method0("cancel")?;
            }
        }
        Ok(())
    }

    /// Forgets the task: it has ended.
    fn clear(&self) {
        let held = lock(&self.task).take();
        drop(held);
    }

    /// Cancels the task from any thread, without waiting for the GIL.
    fn cancel(self: &Arc<Self>) {
        if self.cancelled.swap(true, Ordering::SeqCst) || lock(&self.task).is_none() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let this = Arc::clone(self);
        runtime.spawn_blocking(move || {
            attach(|py| {
                let held = lock(&this.task).take();
                if let Some((event_loop, task)) = held
                    && let Ok(cancel) = task.bind(py).getattr("cancel")
                {
                    // Fails if the loop is closed, and then the task is gone too.
                    let _ = event_loop.call_method1(py, "call_soon_threadsafe", (cancel,));
                }
            });
        });
    }
}

struct CancelOnDrop(Arc<TaskSlot>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        // Nothing to do after the end: the slot is empty then.
        self.0.cancel();
    }
}

/// The Python side of a call. Held by the thread or the loop callbacks that carry it out, so that the receiver sees
/// it if they go away.
struct Work<J: Job> {
    job: J,
    send: Mutex<Option<oneshot::Sender<J::Out>>>,
    task: Arc<TaskSlot>,
    stop: StopSignal,
}

impl<J: Job> Work<J> {
    fn begin(self: &Arc<Self>, py: Python<'_>, link: &Link, counted: Counted) {
        let begun = link.origin(py, &self.stop).and_then(|origin| {
            let (context, event_loop) = origin;
            match event_loop {
                _ if !self.job.callable().is_async => self.run_plain(&context, counted),
                Some(event_loop) => self.send_to(&context, &event_loop),
                None => self.run_alone(context, counted),
            }
        });
        if let Err(error) = begun {
            self.finish(py, Err(error));
        }
    }

    /// Calls the plain function on a thread of its own.
    fn run_plain(self: &Arc<Self>, context: &Bound<'_, PyAny>, counted: Counted) -> PyResult<()> {
        let py = context.py();
        let (args, kwargs) = self.job.args(py)?;
        let kwargs = kwargs.unwrap_or_else(|| PyDict::new(py));
        let function = self.job.callable().function.bind(py);
        let ended = self.ended(py, counted)?;
        let helper = helper(py)?;
        let args = (
            helper.getattr("plain")?,
            context,
            function,
            PyTuple::new(py, args)?,
            kwargs,
            ended,
        );
        helper.call_method1("start", args).map(drop)
    }

    /// What `call.py` calls with the result or the exception. The call counts as running until then.
    fn ended<'py>(
        self: &Arc<Self>,
        py: Python<'py>,
        counted: Counted,
    ) -> PyResult<Bound<'py, PyCFunction>> {
        let work = Arc::clone(self);
        once(py, move |args| {
            work.task.clear();
            let value = args
                .extract()
                .and_then(|(value, error): (_, Option<Bound<'_, PyAny>>)| {
                    error.map_or(Ok(value), |e| Err(PyErr::from_value(e)))
                });
            work.finish(args.py(), value);
            drop(counted);
            Ok(None)
        })
    }

    /// Calls the function in `context`.
    fn enter<'py>(&self, context: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let py = context.py();
        let (mut args, kwargs) = self.job.args(py)?;
        args.insert(0, self.job.callable().function.bind(py).clone());
        context.call_method("run", PyTuple::new(py, args)?, kwargs.as_ref())
    }

    /// Starts the coroutine as a task of `event_loop`. Runs on the loop's thread.
    fn start<'py>(
        &self,
        context: &Bound<'py, PyAny>,
        event_loop: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        if self.task.cancelled.load(Ordering::SeqCst) {
            return Err(CancelledError::new_err(()));
        }
        let coroutine = self.enter(context)?;
        let options = PyDict::new(context.py());
        options.set_item("context", context)?;
        let task = event_loop.call_method("create_task", (coroutine,), Some(&options))?;
        self.task.hold(event_loop, &task)?;
        Ok(task)
    }

    /// Runs the coroutine on the caller's loop, from this thread.
    fn send_to(
        self: &Arc<Self>,
        context: &Bound<'_, PyAny>,
        event_loop: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let py = context.py();
        let work = Arc::clone(self);
        let (context, own) = (context.clone().unbind(), event_loop.clone().unbind());
        let start = once(py, move |args| {
            let py = args.py();
            let started = work.start(context.bind(py), own.bind(py)).and_then(|task| {
                let work = Arc::clone(&work);
                let ended = once(py, move |args| {
                    work.task.clear();
                    let value = args.get_item(0).and_then(|t| t.call_method0("result"));
                    work.finish(args.py(), value);
                    Ok(None)
                })?;
                task.call_method1("add_done_callback", (ended,)).map(drop)
            });
            if let Err(error) = started {
                work.finish(py, Err(error));
            }
            Ok(None)
        })?;
        event_loop
            .call_method1("call_soon_threadsafe", (start,))
            .map(drop)
    }

    /// Runs the coroutine to its end on a loop of its own, on a thread of its own.
    fn run_alone(self: &Arc<Self>, context: Bound<'_, PyAny>, counted: Counted) -> PyResult<()> {
        let py = context.py();
        let (work, context) = (Arc::clone(self), context.unbind());
        let create_task = once(py, move |args| {
            let task = work.start(context.bind(args.py()), &args.get_item(0)?)?;
            Ok(Some(task.unbind()))
        })?;
        let ended = self.ended(py, counted)?;
        let helper = helper(py)?;
        let args = (helper.getattr("alone")?, create_task, ended);
        helper.call_method1("start", args).map(drop)
    }

    fn finish(&self, py: Python<'_>, value: PyResult<Bound<'_, PyAny>>) {
        let send = lock(&self.send).take();
        if let Some(send) = send {
            // Nobody waits for it after an interrupt.
            let _ = send.send(self.job.done(py, value));
        }
    }
}

/// Lets go of the Python objects dropped just before it. PyO3 keeps a reference dropped by a thread that is not
/// attached until some thread attaches, and after the end of a session that may never happen.
pub(crate) struct Release;

impl Drop for Release {
    fn drop(&mut self) {
        // Not on an async thread: attaching can wait long for the GIL.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn_blocking(|| attach(|_| ()));
        }
    }
}

/// Writes an exception with its traceback to the `sarathi` logger; `message` has one `%s`, for `name`.
pub(crate) fn log(py: Python<'_>, message: &str, name: &str, error: &PyErr) {
    let write = || -> PyResult<()> {
        let logger = py
            .import("logging")?
            .call_method1("getLogger", ("sarathi",))?;
        let options = PyDict::new(py);
        options.set_item("exc_info", error.value(py))?;
        logger.call_method("error", (message, name), Some(&options))?;
        Ok(())
    };
    // The turn goes on if the author's logging fails.
    if let Err(logging) = write() {
        logging.write_unraisable(py, None);
    }
}
