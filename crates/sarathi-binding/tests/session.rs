// SPDX-License-Identifier: Apache-2.0
//! Sessions with a scripted model: no network, no key.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a test")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use sarathi::agent::TurnEnd;
use sarathi::protocol::{Event, Outcome, RawJson};
use sarathi::tools::{BoxFuture, Mode, Tool, ToolSpec};
use sarathi_binding::{Busy, Model, Next, NoTurn, Session, SessionConfig, Turn, TurnError};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

fn config(replies: Vec<Value>) -> SessionConfig {
    SessionConfig {
        model: Model::scripted(replies).unwrap(),
        system: "You test.".to_owned(),
        store: None,
        mode: Mode::Default,
        max_steps: None,
    }
}

async fn drain(turn: &Turn) -> (Vec<Event>, Result<TurnEnd, TurnError>) {
    let mut events = Vec::new();
    loop {
        match tokio::time::timeout(Duration::from_secs(20), turn.next())
            .await
            .unwrap()
        {
            Next::Event(event) => events.push(event),
            Next::End(end) => return (events, end),
            Next::Waiting => panic!("the async wait does not time out"),
        }
    }
}

/// Says when it was called, then waits for a permit.
#[derive(Clone)]
struct Gate {
    called: Arc<Semaphore>,
    open: Arc<Semaphore>,
    calls: Arc<AtomicUsize>,
}

impl Gate {
    fn new() -> Self {
        Self {
            called: Arc::new(Semaphore::new(0)),
            open: Arc::new(Semaphore::new(0)),
            calls: Arc::default(),
        }
    }

    async fn entered(&self) {
        self.called.acquire().await.unwrap().forget();
    }
}

impl Tool for Gate {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new("gate", "Waits.", json!({"type": "object"})).read_only()
    }

    fn call<'a>(&'a self, _input: &'a Value) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.called.add_permits(1);
            self.open.acquire().await.unwrap().forget();
            Ok("through".to_owned())
        })
    }
}

fn call_gate() -> Value {
    json!({"type": "tool_use", "name": "gate"})
}

#[tokio::test]
async fn a_session_runs_turn_after_turn() {
    let gate = Gate::new();
    gate.open.add_permits(1);
    let replies = vec![call_gate(), json!("one"), json!("two")];
    let session = Session::start(config(replies), vec![Box::new(gate.clone())])
        .await
        .unwrap();
    let (events, end) = drain(&session.run("go").unwrap()).await;
    let end = end.unwrap();
    assert_eq!(end.outcome, Outcome::Finished);
    assert_eq!(end.reply.as_deref(), Some("one"));
    assert!(matches!(events.first(), Some(Event::TurnStarted { .. })));
    assert!(matches!(events.last(), Some(Event::Done { .. })));
    let (_, end) = drain(&session.run("again").unwrap()).await;
    assert_eq!(end.unwrap().reply.as_deref(), Some("two"));
    assert_eq!(gate.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_second_turn_waits_for_the_first() {
    let gate = Gate::new();
    let session = Session::start(
        config(vec![call_gate(), json!("one")]),
        vec![Box::new(gate.clone())],
    )
    .await
    .unwrap();
    assert_eq!(session.steer("early"), Err(NoTurn));
    let turn = session.run("go").unwrap();
    gate.entered().await;
    assert_eq!(session.run("too soon").unwrap_err(), Busy);
    assert_eq!(session.steer("and this"), Ok(()));
    gate.open.add_permits(1);
    assert_eq!(drain(&turn).await.1.unwrap().outcome, Outcome::Finished);
    assert_eq!(session.steer("late"), Err(NoTurn));
}

#[tokio::test]
async fn an_interrupt_stops_its_turn_and_no_other() {
    let gate = Gate::new();
    let session = Session::start(
        config(vec![call_gate(), json!("next")]),
        vec![Box::new(gate.clone())],
    )
    .await
    .unwrap();
    let turn = session.run("go").unwrap();
    gate.entered().await;
    session.interrupt();
    session.interrupt();
    gate.open.add_permits(1);
    assert_eq!(drain(&turn).await.1.unwrap().outcome, Outcome::Interrupted);
    session.interrupt();
    let (_, end) = drain(&session.run("next").unwrap()).await;
    assert_eq!(end.unwrap().outcome, Outcome::Finished);
}

#[tokio::test]
async fn an_interrupt_right_after_the_start_is_not_lost() {
    for _ in 0..50 {
        let gate = Gate::new();
        let session = Session::start(
            config(vec![call_gate(), json!("no")]),
            vec![Box::new(gate.clone())],
        )
        .await
        .unwrap();
        let turn = session.run("go").unwrap();
        session.interrupt();
        gate.open.add_permits(1);
        assert_eq!(drain(&turn).await.1.unwrap().outcome, Outcome::Interrupted);
    }
}

#[tokio::test]
async fn an_abandoned_turn_makes_room() {
    let gate = Gate::new();
    let session = Session::start(
        config(vec![call_gate(), json!("next")]),
        vec![Box::new(gate.clone())],
    )
    .await
    .unwrap();
    let turn = session.run("go").unwrap();
    gate.entered().await;
    session.abandon(&turn);
    let next = session.run("next").unwrap();
    gate.open.add_permits(1);
    let (_, end) = drain(&next).await;
    assert_eq!(end.unwrap().reply.as_deref(), Some("next"));
    assert!(turn.ended());
}

#[tokio::test]
async fn a_steer_reaches_the_new_turn_and_not_the_abandoned_one() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Gate::new();
    let mut config = config(vec![call_gate(), json!("next"), json!("steered")]);
    config.store = Some(dir.path().to_owned());
    let session = Session::start(config, vec![Box::new(gate.clone())])
        .await
        .unwrap();
    let first = session.run("go").unwrap();
    gate.entered().await;
    session.abandon(&first);
    let second = session.run("second question").unwrap();
    assert_eq!(session.steer("more detail"), Ok(()));
    gate.open.add_permits(1);
    let end = drain(&second).await.1.unwrap();
    assert_eq!(end.outcome, Outcome::Finished);
    assert!(first.end().unwrap().unwrap().unsent.is_empty());
    // It came before or after the second turn's last model call: in the log behind the question, or handed back.
    let log = files(dir.path());
    let asked = log.find("second question").unwrap();
    let logged = log.find("more detail").is_some_and(|at| at > asked);
    let returned = end.unsent == [RawJson::string("more detail")];
    assert!(logged != returned, "{log}\n{:?}", end.unsent);
}

/// The text of every file under `dir`.
fn files(dir: &std::path::Path) -> String {
    let mut text = String::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            text += &files(&path);
        } else {
            text += &String::from_utf8_lossy(&std::fs::read(&path).unwrap());
        }
    }
    text
}

#[tokio::test]
async fn a_dropped_session_ends_its_turn() {
    let gate = Gate::new();
    let session = Session::start(config(vec![call_gate()]), vec![Box::new(gate.clone())])
        .await
        .unwrap();
    let turn = session.run("go").unwrap();
    gate.entered().await;
    drop(session);
    gate.open.add_permits(1);
    assert_eq!(drain(&turn).await.1.unwrap().outcome, Outcome::Interrupted);
}

#[tokio::test]
async fn a_script_that_ends_fails_the_turn() {
    let session = Session::start(config(vec![]), vec![]).await.unwrap();
    let (events, end) = drain(&session.run("go").unwrap()).await;
    assert_eq!(end.unwrap().outcome, Outcome::Failed);
    let said = events
        .iter()
        .any(|e| matches!(e, Event::Error { detail, .. } if detail.contains("no more replies")));
    assert!(said, "{events:?}");
}

#[tokio::test]
async fn a_store_keeps_the_log_in_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config(vec![json!("hi")]);
    config.store = Some(dir.path().to_owned());
    let session = Session::start(config, vec![]).await.unwrap();
    drain(&session.run("go").unwrap()).await.1.unwrap();
    assert!(std::fs::read_dir(dir.path()).unwrap().next().is_some());
}

#[test]
fn a_runtime_that_goes_away_ends_the_turn() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .unwrap();
    let gate = Gate::new();
    let session = runtime
        .block_on(Session::start(
            config(vec![call_gate()]),
            vec![Box::new(gate.clone())],
        ))
        .unwrap();
    let turn = session.run("go").unwrap();
    runtime.block_on(gate.entered());
    drop(runtime);
    while !matches!(turn.wait(Duration::from_secs(20)), Next::End(Err(_))) {}
    let after = session.run("more").unwrap();
    assert!(matches!(
        after.wait(Duration::from_secs(20)),
        Next::End(Err(_))
    ));
}
