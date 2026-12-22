// SPDX-License-Identifier: Apache-2.0
//! Sessions with a scripted model: no network, no key.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a test")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use sarathi::agent::TurnEnd;
use sarathi::protocol::{Decision, Event, Outcome, RawJson};
use sarathi::tools::{BoxFuture, Mode, StopSignal, Tool, ToolSpec};
use sarathi_binding::{
    Approver, Model, Next, NoTurn, Refused, Session, SessionConfig, Turn, TurnError,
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
    assert_eq!(session.run("too soon").unwrap_err(), Refused::Busy);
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
    assert!(std::fs::read_dir(dir.path()).unwrap().next().is_some());
}

#[tokio::test]
async fn a_stored_session_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = config(vec![json!("one")]);
    first.store = Some(dir.path().to_owned());
    let mut second = config(vec![json!("two")]);
    second.store.clone_from(&first.store);
    let session = Session::start(first, vec![], None).await.unwrap();
    let id = session.id();
    drain(&session.run("go").unwrap()).await.1.unwrap();
    drop(session);
    let session = resumed(&second, id, &[]).await;
    assert_eq!(session.id(), id);
    assert!(!session.unfinished());
    assert_eq!(session.finish().unwrap_err(), Refused::NothingToFinish);
    let (_, end) = drain(&session.run("again").unwrap()).await;
    assert_eq!(end.unwrap().reply.as_deref(), Some("two"));
}

/// Resumes once the task of the session that had the log has let go of it.
async fn resumed(
    config: &SessionConfig,
    id: sarathi::protocol::SessionId,
    tools: &[Gate],
) -> Session {
    let mut tries = 0;
    loop {
        let tools = tools.iter().map(|t| Box::new(t.clone()) as Box<dyn Tool>);
        match Session::resume(config.clone(), id, tools.collect(), None).await {
            Ok(session) => return session,
            Err(e) => {
                tries += 1;
                assert!(tries < 200, "{e}");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }
}

/// Runs a turn on a runtime of its own and drops the runtime while the turn's tool runs, as a killed process would.
fn cut_short(config: SessionConfig) -> sarathi::protocol::SessionId {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let gate = Gate::new();
    let (id, session) = runtime.block_on(async {
        let session = Session::start(config, vec![Box::new(gate.clone())], None)
            .await
            .unwrap();
        session.run("go").unwrap();
        gate.entered().await;
        (session.id(), session)
    });
    drop(runtime);
    drop(session);
    id
}

#[test]
fn a_turn_cut_short_is_finished_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = config(vec![call_gate()]);
    first.store = Some(dir.path().to_owned());
    let mut second = config(vec![json!("done now"), json!("next")]);
    second.store.clone_from(&first.store);
    let id = cut_short(first);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let gate = Gate::new();
        gate.open.add_permits(1);
        let session = resumed(&second, id, &[gate]).await;
        assert!(session.unfinished());
        assert_eq!(session.run("too soon").unwrap_err(), Refused::Unfinished);
        let turn = session.finish().unwrap();
        assert!(!session.unfinished());
        let (events, end) = drain(&turn).await;
        assert!(matches!(events.first(), Some(Event::TurnStarted { .. })));
        assert_eq!(end.unwrap().reply.as_deref(), Some("done now"));
        assert!(!session.unfinished());
        let (_, end) = drain(&session.run("again").unwrap()).await;
        assert_eq!(end.unwrap().reply.as_deref(), Some("next"));
    });
}

#[test]
fn an_abandoned_finish_closes_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = config(vec![call_gate()]);
    first.store = Some(dir.path().to_owned());
    let mut second = config(vec![json!("a"), json!("b")]);
    second.store.clone_from(&first.store);
    let id = cut_short(first);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let session = resumed(&second, id, &[Gate::new()]).await;
        let turn = session.finish().unwrap();
        session.abandon(&turn);
        let (_, end) = drain(&session.run("go on").unwrap()).await;
        assert_eq!(end.unwrap().outcome, Outcome::Finished);
    });
}

#[tokio::test]
async fn resuming_needs_a_store_that_has_the_session() {
    let mut config = config(vec![]);
    let session = Session::start(config.clone(), vec![], None).await.unwrap();
    let id = session.id();
    let error = Session::resume(config.clone(), id, vec![], None).await;
    assert!(matches!(error, Err(sarathi_binding::StartError::NoStore)));
    let dir = tempfile::tempdir().unwrap();
    config.store = Some(dir.path().to_owned());
    let error = Session::resume(config, id, vec![], None).await;
    assert!(matches!(error, Err(sarathi_binding::StartError::Build(_))));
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

    fn call<'a>(&'a self, _input: &'a Value) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async { Err("called without a stop signal".to_owned()) })
    }

    fn call_until<'a>(
        &'a self,
        input: &'a Value,
        stop: StopSignal,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            if input["now"] != json!(true) {
                stop.stopped().await;
                return Ok("stopped early".to_owned());
            }
            Ok("written".to_owned())
        })
    }
}

/// Panics before it returns its future, or inside it with `"late": true`.
struct Panics;

impl Tool for Panics {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new("panics", "Panics.", json!({"type": "object"})).read_only()
    }

    fn call<'a>(&'a self, input: &'a Value) -> BoxFuture<'a, Result<String, String>> {
        assert!(input["late"] == json!(true), "a secret path");
        Box::pin(async {
            tokio::task::yield_now().await;
            panic!("a secret path")
        })
    }
}

#[tokio::test]
async fn a_tool_that_panics_is_an_error_the_model_reads() {
    let call = |late: bool| json!({"type": "tool_use", "name": "panics", "input": {"late": late}});
    let replies = vec![call(false), call(true), json!("one"), json!("two")];
    let session = Session::start(config(replies), vec![Box::new(Panics)], None)
        .await
        .unwrap();
    let (events, end) = drain(&session.run("go").unwrap()).await;
    assert_eq!(end.unwrap().outcome, Outcome::Finished);
    let failed = (true, "the tool failed: it panicked");
    assert_eq!(results(&events), [failed, failed]);
    // The session is still there.
    let (_, end) = drain(&session.run("again").unwrap()).await;
    assert_eq!(end.unwrap().outcome, Outcome::Finished);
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
    ]);
    // The inputs differ: the core does not run a third identical call.
    let call =
        |n: u32| json!({"type": "tool_use", "name": "write", "input": {"now": true, "call": n}});
    let mut replies: Vec<Value> = (0..4).map(call).collect();
    replies.push(json!("done"));
    let session = Session::start(config(replies), vec![Box::new(Write)], Some(approver))
        .await
        .unwrap();
    let (events, end) = drain(&session.run("go").unwrap()).await;
    assert_eq!(end.unwrap().outcome, Outcome::Finished);
    let results = results(&events);
    assert_eq!(results.len(), 4, "{events:?}");
    assert!(results[0].0 && results[0].1.contains("not today"));
    assert_eq!(results[1..], [(false, "written"); 3]);
    // The fourth call was allowed by the third answer.
    assert_eq!(asked.available_permits(), 3);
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
