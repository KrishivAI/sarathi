// SPDX-License-Identifier: Apache-2.0
//! The signal that asks a running call to stop.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::Notify;

/// Fires once, when an interrupt asks a running tool to stop.
#[derive(Debug, Clone, Default)]
pub struct StopSignal(Arc<StopInner>);

#[derive(Debug, Default)]
struct StopInner {
    fired: AtomicBool,
    notify: Notify,
}

impl StopSignal {
    /// A signal that has not fired.
    pub fn new() -> Self {
        StopSignal::default()
    }

    /// A signal that has already fired: for a host testing how its tool stops.
    pub fn fired() -> Self {
        let s = StopSignal::default();
        s.fire();
        s
    }

    /// Whether it fired.
    pub fn is_stopped(&self) -> bool {
        self.0.fired.load(Ordering::Acquire)
    }

    /// Waits until it fires.
    pub async fn stopped(&self) {
        loop {
            // Registered before the check, so a fire between the check and the wait is not missed.
            let mut notified = std::pin::pin!(self.0.notify.notified());
            notified.as_mut().enable();
            if self.is_stopped() {
                return;
            }
            notified.await;
        }
    }

    /// Asks the call to stop. Only the one who runs the call fires it: the core on an interrupt, or a host that
    /// uses `ToolRunner` or tests a tool. A tool that fires its own call's signal only tells itself.
    pub fn fire(&self) {
        self.0.fired.store(true, Ordering::Release);
        self.0.notify.notify_waiters();
    }
}
