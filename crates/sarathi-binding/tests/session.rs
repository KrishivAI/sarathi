// SPDX-License-Identifier: Apache-2.0
//! Sessions with a scripted model: no network, no key.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a test")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use sarathi::agent::TurnEnd;
use sarathi::protocol::{Decision, Event, Outcome, RawJson};
use sarathi::tools::{BoxFuture, CallContext, Mode, StopSignal, Tool, ToolSpec};
use sarathi_binding::{
    Approver, Busy, Model, Next, NoTurn, Session, SessionConfig, Turn, TurnError,
};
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

    fn call<'a>(
        &'a self,
        _input: &'a Value,
        _cx: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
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
    let session = Session::start(config(replies), vec![Box::new(gate.clone())], None)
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
        None,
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
        None,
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
            None,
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
        None,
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
    let session = Session::start(config, vec![Box::new(gate.clone())], None)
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
    let log = records(dir.path());
    let place = |text: &str| {
        log.iter()
            .position(|l| l["kind"] == "message.user" && l["content"] == text)
    };
    let asked = place("second question").unwrap();
    let steer = place("more detail");
    let logged = steer.is_some_and(|at| at > asked && log[at]["steer"] == true);
    let returned = end.unsent == [RawJson::string("more detail")];
    assert!(logged != returned, "{log:?}\n{:?}", end.unsent);
    let ends = log.iter().filter(|l| l["kind"] == "turn.end");
    let ends: Vec<_> = ends.map(|l| &l["outcome"]).collect();
    assert_eq!(ends, ["interrupted", "finished"]);
}

/// The entries of the logs under `dir`, without their header lines.
fn records(dir: &std::path::Path) -> Vec<Value> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            entries.extend(records(&path));
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            let text = std::fs::read_to_string(&path).unwrap();
            let lines = text.lines().skip(1);
            entries.extend(lines.map(|l| serde_json::from_str::<Value>(l).unwrap()));
        }
    }
    entries
}

#[tokio::test]
async fn a_dropped_session_ends_its_turn() {
    let gate = Gate::new();
    let session = Session::start(
        config(vec![call_gate()]),
        vec![Box::new(gate.clone())],
        None,
    )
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
    let session = Session::start(config(vec![]), vec![], None).await.unwrap();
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
    let session = Session::start(config, vec![], None).await.unwrap();
    drain(&session.run("go").unwrap()).await.1.unwrap();
    let log = records(dir.path());
    let entry = |kind: &str| {
        let mut found = log.iter().filter(|l| l["kind"] == kind);
        let one = found
            .next()
            .unwrap_or_else(|| panic!("no {kind} in {log:?}"));
        assert!(found.next().is_none(), "two {kind} in {log:?}");
        one
    };
    assert_eq!(entry("message.user")["content"], "go");
    let answer = entry("model.response");
    assert_eq!(answer["body"]["content"][0]["text"], "hi");
    assert_eq!(entry("message.assistant")["from"], answer["seq"]);
    assert_eq!(entry("turn.end")["outcome"], "finished");
}

#[tokio::test]
async fn a_turn_of_another_session_is_not_abandoned() {
    let gate = Gate::new();
    let script = || config(vec![call_gate(), json!("one")]);
    let tool = || -> Vec<Box<dyn Tool>> { vec![Box::new(gate.clone())] };
    let one = Session::start(script(), tool(), None).await.unwrap();
    let other = Session::start(script(), tool(), None).await.unwrap();
    let turns = [one.run("go").unwrap(), other.run("go").unwrap()];
    gate.entered().await;
    gate.entered().await;
    one.abandon(&turns[1]);
    gate.open.add_permits(2);
    for turn in &turns {
        let (events, end) = drain(turn).await;
        assert_eq!(end.unwrap().outcome, Outcome::Finished);
        assert!(!events.is_empty());
    }
}

#[tokio::test]
async fn an_earlier_turn_abandoned_again_leaves_the_running_one_alone() {
    let gate = Gate::new();
    let replies = vec![call_gate(), call_gate(), json!("two")];
    let session = Session::start(config(replies), vec![Box::new(gate.clone())], None)
        .await
        .unwrap();
    let first = session.run("go").unwrap();
    gate.entered().await;
    session.abandon(&first);
    let second = session.run("more").unwrap();
    session.abandon(&first);
    gate.entered().await;
    session.abandon(&first);
    gate.open.add_permits(2);
    let end = drain(&second).await.1.unwrap();
    assert_eq!(end.outcome, Outcome::Finished);
    assert_eq!(end.reply.as_deref(), Some("two"));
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
            None,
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

/// A tool that writes, so it needs approval. It ends when it is asked to stop, or at once with `"now": true`.
struct Write;

impl Tool for Write {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new("write", "Writes.", json!({"type": "object"}))
    }

    fn subject(&self, input: &Value) -> Option<String> {
        input.get("path")?.as_str().map(str::to_owned)
    }

    fn call<'a>(
        &'a self,
        input: &'a Value,
        cx: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            if input["now"] != json!(true) {
                cx.stop.stopped().await;
                return Ok("stopped early".to_owned());
            }
            Ok("written".to_owned())
        })
    }
}

fn call_write(now: bool) -> Value {
    json!({"type": "tool_use", "name": "write", "input": {"now": now}})
}

/// Gives its answers in order; waits for ever when there are none left, and panics on `None`.
struct Answers {
    left: std::sync::Mutex<Vec<Option<Decision>>>,
    asked: Arc<Semaphore>,
}

impl Answers {
    fn new(mut answers: Vec<Option<Decision>>) -> (Arc<Self>, Arc<Semaphore>) {
        answers.reverse();
        let asked = Arc::new(Semaphore::new(0));
        let left = answers.into();
        let this = Self {
            left,
            asked: Arc::clone(&asked),
        };
        (Arc::new(this), asked)
    }
}

impl Approver for Answers {
    fn decide<'a>(
        &'a self,
        tool: &'a str,
        input: &'a RawJson,
        _stop: StopSignal,
    ) -> BoxFuture<'a, Decision> {
        Box::pin(async move {
            assert_eq!(tool, "write");
            assert!(input.as_str().contains("now"));
            self.asked.add_permits(1);
            let answer = self.left.lock().unwrap().pop();
            match answer {
                Some(decision) => decision.unwrap(),
                None => std::future::pending().await,
            }
        })
    }
}

fn results(events: &[Event]) -> Vec<(bool, &str)> {
    let result = |event| match event {
        &Event::ToolFinished {
            is_error,
            ref preview,
            ..
        } => Some((is_error, &**preview)),
        _ => None,
    };
    events.iter().filter_map(result).collect()
}

fn errors(events: &[Event]) -> usize {
    let error = |e: &&Event| matches!(e, Event::Error { .. });
    events.iter().filter(error).count()
}

#[tokio::test]
async fn the_approver_decides_each_call() {
    let no = Decision::Deny {
        reason: "not today".into(),
    };
    let (approver, asked) = Answers::new(vec![
        Some(no),
        Some(Decision::AllowOnce),
        Some(Decision::AllowAlways),
        Some(Decision::AllowOnce),
    ]);
    // The inputs differ: the core does not run a third identical call.
    let call = |(n, path): (usize, &str)| json!({"type": "tool_use", "name": "write", "input": {"now": true, "path": path, "call": n}});
    let paths = ["a", "a", "a", "a", "b"];
    let mut replies: Vec<Value> = paths.into_iter().enumerate().map(call).collect();
    replies.push(json!("done"));
    let session = Session::start(config(replies), vec![Box::new(Write)], Some(approver))
        .await
        .unwrap();
    let (events, end) = drain(&session.run("go").unwrap()).await;
    assert_eq!(end.unwrap().outcome, Outcome::Finished);
    let results = results(&events);
    assert_eq!(results.len(), 5, "{events:?}");
    assert!(results[0].0 && results[0].1.contains("not today"));
    assert_eq!(results[1..], [(false, "written"); 4]);
    // The third answer allowed the fourth call, which has the same subject, but not the fifth.
    assert_eq!(asked.available_permits(), 4);
}

#[tokio::test]
async fn without_an_approver_a_call_that_asks_is_denied() {
    let replies = vec![call_write(true), json!("done")];
    let session = Session::start(config(replies), vec![Box::new(Write)], None)
        .await
        .unwrap();
    let (events, end) = drain(&session.run("go").unwrap()).await;
    assert_eq!(end.unwrap().outcome, Outcome::Finished);
    assert!(results(&events)[0].0);
}

#[tokio::test]
async fn an_approver_that_panics_denies() {
    let (approver, asked) = Answers::new(vec![None]);
    let replies = vec![call_write(true), call_write(true), json!("done")];
    let session = Session::start(config(replies), vec![Box::new(Write)], Some(approver))
        .await
        .unwrap();
    let (events, end) = drain(&session.run("go").unwrap()).await;
    assert_eq!(end.unwrap().outcome, Outcome::Finished);
    let results = results(&events);
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|r| r.0 && r.1.contains("did not answer"))
    );
    assert_eq!(asked.available_permits(), 1);
}

#[tokio::test]
async fn an_interrupt_ends_a_question() {
    let (approver, asked) = Answers::new(vec![]);
    let session = Session::start(
        config(vec![call_write(true), json!("next")]),
        vec![Box::new(Write)],
        Some(approver),
    )
    .await
    .unwrap();
    let turn = session.run("go").unwrap();
    asked.acquire().await.unwrap().forget();
    session.interrupt();
    let (events, end) = drain(&turn).await;
    assert_eq!(end.unwrap().outcome, Outcome::Interrupted);
    assert_eq!(errors(&events), 0, "{events:?}");
    let (events, end) = drain(&session.run("next").unwrap()).await;
    assert_eq!(end.unwrap().outcome, Outcome::Finished);
    assert_eq!(errors(&events), 0, "{events:?}");
}

#[tokio::test]
async fn an_interrupt_reaches_the_tool_that_runs() {
    let mut config = config(vec![call_write(false)]);
    config.mode = Mode::Bypass;
    let session = Session::start(config, vec![Box::new(Write)], None)
        .await
        .unwrap();
    let turn = session.run("go").unwrap();
    let mut events = Vec::new();
    while !matches!(events.last(), Some(Event::ToolStarted { .. })) {
        match turn.next().await {
            Next::Event(event) => events.push(event),
            other => panic!("{other:?}"),
        }
    }
    session.interrupt();
    let (events, end) = drain(&turn).await;
    assert_eq!(end.unwrap().outcome, Outcome::Interrupted);
    assert_eq!(results(&events), [(false, "stopped early")]);
}
