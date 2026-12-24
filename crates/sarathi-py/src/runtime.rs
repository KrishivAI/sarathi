// SPDX-License-Identifier: Apache-2.0
//! The process's one tokio runtime.

use std::sync::OnceLock;

use pyo3::prelude::*;
use tokio::runtime::{Builder, Runtime};

use crate::errors::SarathiError;

/// The async threads only pass messages and read sockets; tools run on the blocking pool.
const MAX_WORKERS: usize = 4;

static RUNTIME: OnceLock<(u32, Runtime)> = OnceLock::new();

/// The runtime, started on first use. A forked child has none of its threads, so it gets an error, not a hang.
pub(crate) fn get() -> PyResult<&'static Runtime> {
    let pid = std::process::id();
    let (owner, runtime) = match RUNTIME.get() {
        Some(started) => started,
        None => {
            let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
            let built = Builder::new_multi_thread()
                .worker_threads(workers.min(MAX_WORKERS))
                .thread_name("sarathi")
                .enable_all()
                .build()
                .map_err(|e| SarathiError::new_err(format!("cannot start the runtime: {e}")))?;
            RUNTIME.get_or_init(|| (pid, built))
        }
    };
    if *owner == pid {
        Ok(runtime)
    } else {
        Err(SarathiError::new_err(
            "sarathi was used before this process was forked and cannot be used in the child; \
             start the process with the `spawn` method",
        ))
    }
}
