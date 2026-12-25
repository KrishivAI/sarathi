// SPDX-License-Identifier: Apache-2.0
//! One turn, between the task that runs it and the reader of its events.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sarathi::agent::TurnEnd;
use sarathi::protocol::{Event, Op};
use sarathi::tools::StopSignal;
use tokio::sync::Notify;

/// The turn did not run, or could not be recorded. (A turn that ran and failed has an end with its outcome.)
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TurnError(pub(crate) String);

/// What a reader gets next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// An event.
    Event(Event),
    /// The turn has ended and every event was read.
    End(Result<TurnEnd, TurnError>),
    /// Nothing came within the wait.
    Waiting,
}

#[derive(Debug, Default)]
struct State {
    events: VecDeque<Event>,
    end: Option<Result<TurnEnd, TurnError>>,
    interrupted: bool,
    abandoned: bool,
    /// The driver runs this turn, so what is sent to it now reaches this turn and not the one before.
    open: bool,
    /// Steers given before that.
    held: Vec<Op>,
}

/// A turn's events and end. The task that runs the turn writes, one reader reads; any thread may interrupt it through
/// its [`Session`](crate::Session).
///
/// The queue does not grow with a slow reader's delay as fast as the stream does: a delta joins the one before it
/// when that one is of the same block and not read yet.
#[derive(Debug, Default)]
pub struct Turn {
    state: Mutex<State>,
    ready: Condvar,
    notify: Notify,
    /// Fires at an interrupt and at the end.
    stop: StopSignal,
}

impl Turn {
    /// The next event or the end, waiting at most `timeout` for it. Blocks the thread: never call it on a runtime's
    /// own threads.
    pub fn wait(&self, timeout: Duration) -> Next {
        let guard = self.lock();
        let (mut state, _) = self
            .ready
            .wait_timeout_while(guard, timeout, |s| s.events.is_empty() && s.end.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        take(&mut state)
    }

    /// The next event or the end. Dropping the future loses nothing.
    pub async fn next(&self) -> Next {
        loop {
            self.ready().await;
            let next = self.try_next();
            if next != Next::Waiting {
                return next;
            }
        }
    }

    /// The next event or the end, if it is there.
    pub fn try_next(&self) -> Next {
        take(&mut self.lock())
    }

    /// Waits until [`try_next`](Self::try_next) has something to give. One task at a time may wait.
    pub async fn ready(&self) {
        loop {
            let notified = self.notify.notified();
            {
                let state = self.lock();
                if !state.events.is_empty() || state.end.is_some() {
                    return;
                }
            }
            // A `notify_one` between the look and this wait is kept as a permit.
            notified.await;
        }
    }

    /// Whether the turn has ended (its events may still be unread).
    pub fn ended(&self) -> bool {
        self.lock().end.is_some()
    }

    /// How the turn ended, or `None` while it runs.
    pub fn end(&self) -> Option<Result<TurnEnd, TurnError>> {
        self.lock().end.clone()
    }

    pub(crate) fn push(&self, event: Event) {
        let mut state = self.lock();
        if state.abandoned {
            return;
        }
        if let Some(event) = merge(state.events.back_mut(), event) {
            state.events.push_back(event);
        }
        drop(state);
        self.wake();
    }

    /// Marks the turn interrupted and calls `send`, unless it has ended. `send` runs under the lock that
    /// [`finish`](Self::finish) takes, so what it sends arrives before the turn's end is known.
    pub(crate) fn interrupt(&self, abandon: bool, send: impl FnOnce()) {
        let mut state = self.lock();
        if state.end.is_some() {
            return;
        }
        state.interrupted = true;
        if abandon {
            state.abandoned = true;
            state.events.clear();
        }
        send();
        drop(state);
        self.stop.fire();
    }

    /// Marks the turn open and sends what was asked of it before: the steers, and an interrupt.
    pub(crate) fn open(&self, mut send: impl FnMut(Op)) {
        let mut state = self.lock();
        state.open = true;
        for op in state.held.drain(..) {
            send(op);
        }
        if state.interrupted {
            send(Op::Interrupt);
        }
    }

    /// Sends the steer `op`, or keeps it until the turn is open; `false` when the turn has ended or was abandoned:
    /// nobody would learn that the model did not see it.
    pub(crate) fn steer(&self, op: Op, send: impl FnOnce(Op)) -> bool {
        let mut state = self.lock();
        if state.end.is_some() || state.abandoned {
            return false;
        }
        if state.open {
            send(op);
        } else {
            state.held.push(op);
        }
        true
    }

    /// Calls `send` unless the turn has ended or was interrupted.
    pub(crate) fn while_wanted(&self, send: impl FnOnce()) {
        let state = self.lock();
        if state.end.is_none() && !state.interrupted {
            send();
        }
    }

    /// Fires when the turn is interrupted or ends.
    pub(crate) fn stop(&self) -> &StopSignal {
        &self.stop
    }

    pub(crate) fn abandoned(&self) -> bool {
        self.lock().abandoned
    }

    fn finish(&self, end: Result<TurnEnd, TurnError>) {
        // First, so that whoever sees that the next turn may start also sees this one stopped.
        self.stop.fire();
        self.lock().end.get_or_insert(end);
        self.wake();
    }

    fn wake(&self) {
        self.ready.notify_all();
        self.notify.notify_one();
    }

    /// The state is whole after every step, so a panic elsewhere does not spoil it.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn take(state: &mut State) -> Next {
    if let Some(event) = state.events.pop_front() {
        return Next::Event(event);
    }
    state.end.clone().map_or(Next::Waiting, Next::End)
}

/// Adds `event` to `last` if both are deltas of one block, or gives it back.
fn merge(last: Option<&mut Event>, event: Event) -> Option<Event> {
    if let Some(Event::Delta {
        block: last_block,
        kind: last_kind,
        text: last_text,
    }) = last
        && let Event::Delta { block, kind, text } = &event
        && block == last_block
        && kind == last_kind
    {
        let mut joined = String::from(std::mem::take(last_text));
        joined.push_str(text);
        *last_text = joined.into();
        return None;
    }
    Some(event)
}

/// The running side of a turn. Dropping it without [`end`](Self::end) (the task panicked or its runtime went away)
/// ends the turn with an error, so a reader never waits for ever.
#[derive(Debug)]
pub(crate) struct Running(pub(crate) Arc<Turn>);

impl Running {
    pub(crate) fn end(self, end: Result<TurnEnd, TurnError>) {
        self.0.finish(end);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.finish(Err(TurnError(
            "the session stopped before the turn ended".to_owned(),
        )));
    }
}

#[cfg(test)]
mod tests {
    use sarathi::protocol::{DeltaKind, RawJson};

    use super::*;

    fn delta(block: u32, text: &str) -> Event {
        Event::Delta {
            block,
            kind: DeltaKind::Text,
            text: text.into(),
        }
    }

    fn steer(text: &str) -> Op {
        Op::Steer {
            content: RawJson::string(text),
        }
    }

    #[test]
    fn unread_deltas_of_a_block_are_joined() {
        let turn = Turn::default();
        for (block, text) in [(0, "a"), (0, "b"), (1, "c")] {
            turn.push(delta(block, text));
        }
        assert_eq!(turn.wait(Duration::ZERO), Next::Event(delta(0, "ab")));
        assert_eq!(turn.wait(Duration::ZERO), Next::Event(delta(1, "c")));
        assert_eq!(turn.wait(Duration::ZERO), Next::Waiting);
        turn.push(delta(1, "d"));
        assert_eq!(turn.wait(Duration::ZERO), Next::Event(delta(1, "d")));
    }

    #[test]
    fn an_abandoned_turn_takes_no_steer() {
        let turn = Turn::default();
        assert!(turn.steer(steer("a"), |_| {}));
        turn.interrupt(true, || {});
        assert!(!turn.steer(steer("b"), |_| {}));
    }

    #[test]
    fn a_dropped_writer_ends_the_turn() {
        let turn = Arc::new(Turn::default());
        let reader = {
            let turn = Arc::clone(&turn);
            std::thread::spawn(move || turn.wait(Duration::from_secs(30)))
        };
        drop(Running(Arc::clone(&turn)));
        let stopped = TurnError("the session stopped before the turn ended".into());
        assert_eq!(reader.join().unwrap(), Next::End(Err(stopped)));
        assert!(turn.ended());
    }

    #[test]
    fn nothing_is_sent_to_a_turn_that_ended() {
        let turn = Turn::default();
        let mut sent = 0;
        turn.interrupt(false, || sent += 1);
        turn.finish(Err(TurnError("over".into())));
        turn.interrupt(false, || sent += 1);
        assert!(!turn.steer(steer("late"), |_| sent += 1));
        assert_eq!(sent, 1);
    }

    #[test]
    fn a_steer_waits_until_its_turn_is_open() {
        let turn = Turn::default();
        let mut sent = Vec::new();
        assert!(turn.steer(steer("early"), |op| sent.push(op)));
        assert_eq!(sent, []);
        turn.open(|op| sent.push(op));
        assert!(turn.steer(steer("now"), |op| sent.push(op)));
        assert_eq!(sent, [steer("early"), steer("now")]);
    }

    #[test]
    fn an_early_interrupt_is_sent_again_when_the_turn_opens() {
        let turn = Turn::default();
        turn.interrupt(false, || ());
        let mut sent = Vec::new();
        turn.open(|op| sent.push(op));
        assert_eq!(sent, [Op::Interrupt]);
    }

    #[tokio::test]
    async fn the_async_wait_sees_events_and_the_end() {
        let turn = Arc::new(Turn::default());
        let writer = Arc::clone(&turn);
        tokio::spawn(async move {
            writer.push(delta(0, "a"));
            tokio::task::yield_now().await;
            writer.finish(Err(TurnError("over".into())));
        });
        assert_eq!(turn.next().await, Next::Event(delta(0, "a")));
        assert_eq!(turn.next().await, Next::End(Err(TurnError("over".into()))));
    }
}
