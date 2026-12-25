// SPDX-License-Identifier: Apache-2.0
//! Calls of JavaScript functions from a turn's task.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use sarathi::tools::{BoxFuture, StopSignal};

/// The function cannot answer: its event loop has ended, or nothing can settle its promise any more.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Gone;

/// A function of the TypeScript half, which answers a call with JSON.
pub(crate) trait Callback: Send + Sync + 'static {
    /// Calls the function. The call is on its way once the future was polled.
    fn call(&self, call: u32, input: String) -> BoxFuture<'_, Result<String, Gone>>;

    /// Asks the function to stop working on `call`. It may have answered already.
    fn cancel(&self, call: u32);
}

/// Numbers the calls. One count for the process: the workers' event loops share this library.
static CALLS: AtomicU32 = AtomicU32::new(0);

/// How long a call without an answer waits for the turn to be stopped. The end of an event loop drops its calls and
/// its sessions in any order, a moment apart. Without the wait a turn would ask the model again in between.
const LAST: Duration = Duration::from_secs(5);

/// Calls `callback` with `input` and waits for the answer. When `stop` fires the call is asked to stop and still
/// waited for; when the future is dropped it is asked to stop and forgotten.
pub(crate) async fn ask(
    callback: &dyn Callback,
    input: String,
    stop: &StopSignal,
) -> Result<String, Gone> {
    if stop.is_stopped() {
        return Err(Gone);
    }
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let mut open = Open {
        callback,
        call,
        cancel: true,
    };
    let mut answer = callback.call(call, input);
    // The answer first: its first poll sends the call, which has to go before a cancel.
    let answer = tokio::select! {
        biased;
        answer = &mut answer => answer,
        () = stop.stopped() => {
            open.cancel();
            answer.await
        }
    };
    open.cancel = false;
    if answer.is_err() {
        // Stopped or not, there is no answer.
        let _ = tokio::time::timeout(LAST, stop.stopped()).await;
    }
    answer
}

/// A call without an answer yet.
struct Open<'a> {
    callback: &'a dyn Callback,
    call: u32,
    cancel: bool,
}

impl Open<'_> {
    fn cancel(&mut self) {
        if std::mem::take(&mut self.cancel) {
            self.callback.cancel(self.call);
        }
    }
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::Instant;

    use super::*;
    use crate::fake::Fake;

    #[tokio::test]
    async fn an_answered_call_is_not_cancelled() {
        let fake = Fake::new(|input| Some(format!("{input}!")));
        let answer = ask(&*fake, "a".into(), &StopSignal::new()).await;
        assert_eq!(answer.unwrap(), "a!");
        assert_eq!(fake.seen(), ["a"]);
    }

    #[tokio::test]
    async fn a_stop_cancels_the_call_once_and_waits_for_its_answer() {
        let fake = Fake::new(|_| None);
        let stop = StopSignal::new();
        let (answer, ()) = tokio::join!(ask(&*fake, "a".into(), &stop), async {
            tokio::task::yield_now().await;
            stop.fire();
        });
        assert_eq!(answer.unwrap(), "cancelled");
        assert_eq!(fake.seen(), ["a", "cancel"]);
    }

    #[tokio::test]
    async fn a_dropped_call_is_cancelled() {
        let fake = Fake::new(|_| None);
        let stop = StopSignal::new();
        let asked = ask(&*fake, "a".into(), &stop);
        let waited = tokio::time::timeout(Duration::from_millis(5), asked).await;
        assert!(waited.is_err());
        assert_eq!(fake.seen(), ["a", "cancel"]);
    }

    #[tokio::test]
    async fn a_call_that_lost_its_function_ends_when_the_turn_is_stopped() {
        let fake = Fake::new(|_| None);
        let stop = StopSignal::new();
        let mut asked = Box::pin(ask(&*fake, "a".into(), &stop));
        let early = tokio::time::timeout(Duration::from_millis(5), &mut asked).await;
        assert!(early.is_err());
        fake.end();
        let early = tokio::time::timeout(Duration::from_millis(50), &mut asked).await;
        assert!(early.is_err(), "it did not wait for the stop");
        stop.fire();
        assert_eq!(asked.await, Err(Gone));
        assert_eq!(fake.seen(), ["a"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_lost_its_function_ends_without_a_stop_too() {
        let fake = Fake::new(|_| None);
        let stop = StopSignal::new();
        let start = Instant::now();
        let (answer, ()) = tokio::join!(ask(&*fake, "a".into(), &stop), async {
            tokio::task::yield_now().await;
            fake.end();
        });
        assert_eq!(answer, Err(Gone));
        assert!(start.elapsed() >= LAST);
    }

    #[tokio::test]
    async fn a_stopped_turn_makes_no_call() {
        let fake = Fake::new(|_| None);
        let answer = ask(&*fake, "a".into(), &StopSignal::fired()).await;
        assert_eq!(answer, Err(Gone));
        assert!(fake.seen().is_empty());
    }
}
