// SPDX-License-Identifier: Apache-2.0
//! The process's one tokio runtime, from its first use to the interpreter's exit.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use pyo3::prelude::*;
use sarathi_binding::{Session, Turn};
use tokio::runtime::{Builder, Handle, Runtime};

use crate::call;
use crate::errors::SarathiError;

/// The async threads only pass messages and read sockets; Python tools run on threads of their own.
const MAX_WORKERS: usize = 4;

/// How long the exit waits for interrupted turns and the tools they ran.
const EXIT_WAIT: Duration = Duration::from_secs(1);

struct Started {
    /// The process it was started in.
    pid: u32,
    handle: Handle,
    /// Taken at exit. A forked child never locks this or `turns`: a thread it does not have may hold them.
    runtime: Mutex<Option<Runtime>>,
    turns: Mutex<Vec<(Weak<Session>, Weak<Turn>)>>,
    closed: AtomicBool,
}

static STARTED: OnceLock<Started> = OnceLock::new();

/// The runtime, started on first use. A forked child has none of its threads, so it gets an error, not a hang.
fn started(py: Python<'_>) -> PyResult<&'static Started> {
    let started = match STARTED.get() {
        Some(started) => started,
        None => start(py)?,
    };
    if started.pid != std::process::id() {
        return Err(SarathiError::new_err(
            "sarathi was used before this process was forked and cannot be used in the child; \
             start the process with the `spawn` method",
        ));
    }
    if started.closed.load(Ordering::Acquire) {
        return Err(SarathiError::new_err("the interpreter is exiting"));
    }
    Ok(started)
}

fn start(py: Python<'_>) -> PyResult<&'static Started> {
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let runtime = Builder::new_multi_thread()
        .worker_threads(workers.min(MAX_WORKERS))
        .thread_name("sarathi")
        .enable_all()
        .build()
        .map_err(|e| SarathiError::new_err(format!("cannot start the runtime: {e}")))?;
    let mut first = false;
    let started = STARTED.get_or_init(|| {
        first = true;
        Started {
            pid: std::process::id(),
            handle: runtime.handle().clone(),
            runtime: Mutex::new(Some(runtime)),
            turns: Mutex::default(),
            closed: AtomicBool::new(false),
        }
    });
    if first {
        let at_exit = wrap_pyfunction!(at_exit, py)?;
        py.import("atexit")?.call_method1("register", (at_exit,))?;
    }
    Ok(started)
}

pub(crate) fn get(py: Python<'_>) -> PyResult<&'static Handle> {
    started(py).map(|s| &s.handle)
}

/// Remembers a running turn for the exit.
pub(crate) fn watch(py: Python<'_>, session: &Arc<Session>, turn: &Arc<Turn>) -> PyResult<()> {
    let mut turns = lock(&started(py)?.turns);
    turns.retain(|(_, turn)| turn.upgrade().is_some_and(|t| !t.ended()));
    turns.push((Arc::downgrade(session), Arc::downgrade(turn)));
    Ok(())
}

/// Interrupts the running turns, waits a little for them, and stops the runtime. Otherwise its threads would go on
/// while the interpreter is taken down. A tool that still runs then is left on its own thread.
#[pyfunction]
fn at_exit(py: Python<'_>) {
    let Some(started) = STARTED.get().filter(|s| s.pid == std::process::id()) else {
        return;
    };
    started.closed.store(true, Ordering::Release);
    py.detach(|| {
        let turns = std::mem::take(&mut *lock(&started.turns));
        for session in turns.iter().filter_map(|(session, _)| session.upgrade()) {
            session.interrupt();
        }
        let running = |(_, turn): &(_, Weak<Turn>)| turn.upgrade().is_some_and(|t| !t.ended());
        let until = Instant::now() + EXIT_WAIT;
        while (turns.iter().any(running) || call::any_running()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        call::close();
        if let Some(runtime) = lock(&started.runtime).take() {
            runtime.shutdown_background();
        }
    });
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
