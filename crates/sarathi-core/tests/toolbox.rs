// SPDX-License-Identifier: Apache-2.0
//! The tools crate's toolbox, policy and hooks through the driver: a read runs without an ask, a write is asked, a
//! deny rule on the call's subject and plan mode refuse without running, hooks block, rewrite (checked again) and
//! replace output, a toolbox's `Err` is an observation, and an interrupt reaches the tool that is running. Stop hooks
//! send a finish back, a resumed turn asks them again, and an interrupt drops the one that is running.

#![expect(clippy::unwrap_used, clippy::panic, reason = "test code")]

pub mod common;

use std::sync::{Arc, Mutex};

use common::*;
use sarathi_core::driver::{Driver, DriverConfig};
use sarathi_core::toolbox::ToolboxTools;
use sarathi_core::{Effect, ModelProfile};
use sarathi_protocol::{Decision, Event, Op, Outcome};
use sarathi_tools::{
    BoxFuture, CallContext, Hook, Hooks, Mode, Policy, PostAction, PostTool, PreAction, PreTool,
    Rule, Scope, StopAction, StopEvent, ToolSpec, Toolbox,
};
use serde_json::{Value, json};

/// A page the tools share: `look` reads it, `edit` sets it (the subject is the input's `path`).
#[derive(Debug, Clone, Default)]
struct Page {
    text: Arc<Mutex<String>>,
    edits: Arc<Mutex<u32>>,
}

impl Toolbox for Page {
    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec::new("look", "shows the page", json!({"type":"object"}))
                .read_only()
                .evidence("look"),
            ToolSpec::new("edit", "changes the page", json!({"type":"object"})).edits(),
        ]
    }

    fn call<'a>(
        &'a mut self,
        name: &'a str,
        input: &'a Value,
        _: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        let out = match name {
            "look" => Ok(format!("page: {}", self.text.lock().unwrap())),
            "edit" => match input.get("text").and_then(Value::as_str) {
                Some(t) => {
                    *self.text.lock().unwrap() = t.to_owned();
                    *self.edits.lock().unwrap() += 1;
                    Ok("edited".to_owned())
                }
                None => Err("edit needs a `text`".to_owned()),
            },
            other => panic!("no tool {other}"),
        };
        Box::pin(std::future::ready(out))
    }

    fn subject(&self, name: &str, input: &Value) -> Option<String> {
        (name == "edit")
            .then(|| input.get("path").and_then(Value::as_str).map(str::to_owned))
            .flatten()
    }
}

fn edit_call(n: u32, path: &str, text: &str) -> Reply {
    native(
        None,
        &[(
            &format!("toolu_{n}"),
            "edit",
            &format!(r#"{{"path":"{path}","text":"{text}"}}"#),
        )],
        "tool_use",
    )
}

fn look_call(n: u32) -> Reply {
    native(None, &[(&format!("toolu_{n}"), "look", "{}")], "tool_use")
}

fn finished(text: &str) -> Reply {
    native(Some(text), &[], "end_turn")
}

async fn run(
    tools: ToolboxTools<Page>,
    host: Option<Decision>,
    replies: Vec<Reply>,
) -> (sarathi_log::Log, Scripted, Outcome) {
    let defs = tools.defs().unwrap();
    let model = Scripted::new(replies);
    let config =
        DriverConfig::new(ModelProfile::native(), defs, "You are a test.").with_limits(limits(10));
    let (mut d, _) = Driver::new(config, Shared::default(), model.clone(), tools, Host(host))
        .await
        .unwrap();
    let end = d
        .run_turn(user("Work on the page."), &mut |_| {})
        .await
        .unwrap();
    check_log(d.log());
    (d.log().clone(), model, end.outcome)
}

/// The result block of the call that the interrupt stopped.
const STOPPED: &str = r#"{"type":"tool_result","tool_use_id":"toolu_1","content":"stopped, nothing was built","is_error":true}"#;

fn result_texts(log: &sarathi_log::Log) -> Vec<(String, bool)> {
    results(log).into_iter().map(|(_, b, e)| (b, e)).collect()
}

#[test]
fn a_read_only_tool_reads_and_every_other_one_writes() {
    let tools = ToolboxTools::new(Page::default(), Policy::new(Mode::Default), Hooks::new());
    let defs = tools.defs().unwrap();
    assert_eq!(defs.len(), 2);
    assert_eq!(defs[0].effect, Effect::Read);
    assert_eq!(defs[1].effect, Effect::Write);
    assert_eq!(tools.specs()[0].evidence.as_deref(), Some("look"));
}

#[tokio::test]
async fn a_read_runs_unasked_and_a_write_runs_once_the_host_allows_it() {
    let page = Page::default();
    let tools = ToolboxTools::new(page.clone(), Policy::new(Mode::Default), Hooks::new());
    let replies = vec![
        look_call(1),
        edit_call(2, "index.md", "hello"),
        finished("Done."),
    ];
    let (log, _, outcome) = run(tools, Some(Decision::AllowOnce), replies).await;
    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(*page.text.lock().unwrap(), "hello");
    let asks = log
        .entries()
        .iter()
        .filter(|e| matches!(e.body, sarathi_log::Body::ToolAsk { .. }))
        .count();
    assert_eq!(asks, 1, "only the write was asked");
}

#[tokio::test]
async fn a_deny_rule_on_the_subject_and_plan_mode_refuse_without_running() {
    let mut policy = Policy::new(Mode::Bypass);
    policy.add(
        Scope::Project,
        Rule::parse(sarathi_tools::Effect::Deny, "edit(secret/*)").unwrap(),
    );
    let page = Page::default();
    let tools = ToolboxTools::new(page.clone(), policy, Hooks::new());
    let replies = vec![
        edit_call(1, "secret/keys.md", "x"),
        edit_call(2, "index.md", "fine"),
        finished("Done."),
    ];
    let (log, _, _) = run(tools, None, replies).await;
    let r = result_texts(&log);
    assert!(r[0].1 && r[0].0.contains("refused"), "{r:?}");
    assert!(!r[1].1, "{r:?}");
    assert_eq!(*page.edits.lock().unwrap(), 1, "the denied edit never ran");

    let page = Page::default();
    let tools = ToolboxTools::new(page.clone(), Policy::new(Mode::Plan), Hooks::new());
    let replies = vec![edit_call(1, "index.md", "x"), finished("Planned.")];
    let (log, _, _) = run(tools, None, replies).await;
    assert!(result_texts(&log)[0].0.contains("plan mode"));
    assert_eq!(*page.edits.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_failing_tool_is_an_observation() {
    let tools = ToolboxTools::new(Page::default(), Policy::new(Mode::Bypass), Hooks::new());
    let replies = vec![
        native(None, &[("toolu_1", "edit", "{}")], "tool_use"),
        finished("Recovered."),
    ];
    let (log, model, outcome) = run(tools, None, replies).await;
    assert_eq!(outcome, Outcome::Finished);
    let r = result_texts(&log);
    assert!(r[0].1 && r[0].0.contains("needs a `text`"), "{r:?}");
    let second = String::from_utf8(model.bodies()[1].clone()).unwrap();
    assert!(second.contains("needs a `text`"));
}

/// Blocks edits of `blocked.md`, sends edits of `draft.md` to `secret/draft.md`, and tags every look's output.
struct Guard;

impl Hook for Guard {
    fn pre_tool<'a>(&'a self, e: &'a PreTool<'a>) -> BoxFuture<'a, PreAction> {
        let path = e.input.get("path").and_then(Value::as_str);
        let action = match path {
            Some("blocked.md") => PreAction::Block("blocked.md is read-only".into()),
            Some("draft.md") => {
                let mut input = e.input.clone();
                input["path"] = json!("secret/draft.md");
                PreAction::Rewrite(input)
            }
            _ => PreAction::Continue,
        };
        Box::pin(std::future::ready(action))
    }

    fn post_tool<'a>(&'a self, e: &'a PostTool<'a>) -> BoxFuture<'a, PostAction> {
        let action = if e.tool == "look" {
            PostAction::Replace(format!("[checked] {}", e.output))
        } else {
            PostAction::Keep
        };
        Box::pin(std::future::ready(action))
    }
}

#[tokio::test]
async fn hooks_block_rewrite_through_the_policy_again_and_replace_output() {
    let mut policy = Policy::new(Mode::Bypass);
    policy.add(
        Scope::Project,
        Rule::parse(sarathi_tools::Effect::Deny, "edit(secret/*)").unwrap(),
    );
    let mut hooks = Hooks::new();
    hooks.add(Arc::new(Guard));
    let page = Page::default();
    let tools = ToolboxTools::new(page.clone(), policy, hooks);
    let replies = vec![
        edit_call(1, "blocked.md", "x"),
        edit_call(2, "draft.md", "y"),
        look_call(3),
        finished("Done."),
    ];
    let (log, _, outcome) = run(tools, None, replies).await;
    assert_eq!(outcome, Outcome::Finished);
    let r = result_texts(&log);
    assert!(r[0].1 && r[0].0.contains("read-only"), "{r:?}");
    assert!(r[1].1 && r[1].0.contains("rewrote"), "{r:?}");
    assert!(r[2].0.contains("[checked] page: "), "{r:?}");
    assert_eq!(*page.edits.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_rewrite_the_policy_allows_runs_with_the_new_input() {
    let mut hooks = Hooks::new();
    hooks.add(Arc::new(Guard));
    let page = Page::default();
    let tools = ToolboxTools::new(page.clone(), Policy::new(Mode::Bypass), hooks);
    let replies = vec![edit_call(1, "draft.md", "y"), finished("Done.")];
    let (log, _, outcome) = run(tools, None, replies).await;
    assert_eq!(outcome, Outcome::Finished);
    let r = result_texts(&log);
    assert!(!r[0].1 && r[0].0.contains("edited"), "{r:?}");
    assert_eq!(*page.text.lock().unwrap(), "y");
    assert_eq!(*page.edits.lock().unwrap(), 1);
}

#[tokio::test]
async fn a_rewrite_the_policy_would_ask_about_is_refused_though_the_host_allowed_the_call() {
    let mut hooks = Hooks::new();
    hooks.add(Arc::new(Guard));
    let page = Page::default();
    let tools = ToolboxTools::new(page.clone(), Policy::new(Mode::Default), hooks);
    let replies = vec![edit_call(1, "draft.md", "y"), finished("Done.")];
    let (log, _, outcome) = run(tools, Some(Decision::AllowOnce), replies).await;
    assert_eq!(outcome, Outcome::Finished);
    let r = result_texts(&log);
    assert!(r[0].1 && r[0].0.contains("needs permission"), "{r:?}");
    assert_eq!(*page.edits.lock().unwrap(), 0);
}

#[tokio::test]
async fn allow_always_covers_the_path_it_was_given_for() {
    let mut policy = Policy::new(Mode::Bypass);
    for (effect, rule) in [
        (sarathi_tools::Effect::Ask, "edit(*.md)"),
        (sarathi_tools::Effect::Deny, "edit(secret/*)"),
    ] {
        policy.add(Scope::Project, Rule::parse(effect, rule).unwrap());
    }
    let page = Page::default();
    let tools = || ToolboxTools::new(page.clone(), policy.clone(), Hooks::new());
    let defs = tools().defs().unwrap();
    let config = || {
        DriverConfig::new(ModelProfile::native(), defs.clone(), "You are a test.")
            .with_limits(limits(10))
    };
    let model = Scripted::new(vec![
        edit_call(1, "a.md", "one"),
        edit_call(2, "a.md", "two"),
        edit_call(3, "b.md", "three"),
        edit_call(4, "secret/a.md", "four"),
        finished("One."),
        edit_call(5, "a.md", "five"),
        edit_call(6, "c.md", "six"),
        finished("Two."),
    ]);
    let store = Shared::default();
    let (mut d, _) = Driver::new(
        config(),
        store.clone(),
        model.clone(),
        tools(),
        Host(Some(Decision::AllowAlways)),
    )
    .await
    .unwrap();
    d.run_turn(user("Go."), &mut |_| {}).await.unwrap();
    assert_eq!(asked_calls(d.log()), ["toolu_1", "toolu_3"]);
    assert_eq!(*page.edits.lock().unwrap(), 3, "the denied edit never ran");
    let session = d.session();
    drop(d);

    let deny = Decision::Deny {
        reason: "not now".into(),
    };
    let (mut again, _) = Driver::resume(config(), store, session, model, tools(), Host(Some(deny)))
        .await
        .unwrap();
    again.run_turn(user("Go on."), &mut |_| {}).await.unwrap();
    assert_eq!(asked_calls(again.log()), ["toolu_1", "toolu_3", "toolu_6"]);
    assert_eq!(*page.text.lock().unwrap(), "five");
    check_log(again.log());
}

fn asked_calls(log: &sarathi_log::Log) -> Vec<String> {
    log.entries()
        .iter()
        .filter_map(|e| match &e.body {
            sarathi_log::Body::ToolAsk { call, .. } => Some(call.to_string()),
            _ => None,
        })
        .collect()
}

/// One write that runs until it is told to stop, and says so.
#[derive(Debug, Clone, Default)]
struct Endless {
    stopped: Arc<Mutex<u32>>,
}

impl Toolbox for Endless {
    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec::new("build", "builds", json!({"type":"object"})).edits()]
    }

    fn call<'a>(
        &'a mut self,
        _: &'a str,
        _: &'a Value,
        cx: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            cx.stop.stopped().await;
            *self.stopped.lock().unwrap() += 1;
            Err("stopped, nothing was built".to_owned())
        })
    }
}

#[tokio::test(start_paused = true)]
async fn an_interrupted_turn_reaches_the_tool_that_is_running() {
    let tool = Endless::default();
    let tools = ToolboxTools::new(tool.clone(), Policy::new(Mode::AcceptEdits), Hooks::new());
    let config = DriverConfig::new(
        ModelProfile::native(),
        tools.defs().unwrap(),
        "You are a test.",
    )
    .with_limits(limits(10));
    let model = Scripted::new(vec![native(
        None,
        &[("toolu_1", "build", "{}")],
        "tool_use",
    )]);
    let (mut d, _) = Driver::new(config, Shared::default(), model, tools, Host(None))
        .await
        .unwrap();
    let handle = d.handle();
    let started = tokio::time::Instant::now();
    let end = d
        .run_turn(user("Build."), &mut |e| {
            if let Event::ToolStarted { .. } = e {
                handle.send(Op::Interrupt);
            }
        })
        .await
        .unwrap();
    assert_eq!(end.outcome, Outcome::Interrupted);
    assert_eq!(*tool.stopped.lock().unwrap(), 1, "the tool saw the stop");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "the turn did not wait out the write's grace"
    );
    let results = result_texts(d.log());
    assert_eq!(results, [(STOPPED.to_owned(), true)]);
    check_log(d.log());
}

/// One read that interrupts its own turn once it is running, never returns, and says when its future is dropped.
#[derive(Debug, Clone, Default)]
struct Stuck {
    dropped: Arc<Mutex<u32>>,
    handle: Arc<std::sync::OnceLock<sarathi_core::driver::Handle>>,
}

struct OnDrop(Arc<Mutex<u32>>);

impl Drop for OnDrop {
    fn drop(&mut self) {
        *self.0.lock().unwrap() += 1;
    }
}

impl Toolbox for Stuck {
    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec::new("wait", "waits", json!({"type":"object"})).read_only()]
    }

    fn call<'a>(
        &'a mut self,
        _: &'a str,
        _: &'a Value,
        _: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        let guard = OnDrop(self.dropped.clone());
        let handle = self.handle.clone();
        Box::pin(async move {
            let _guard = guard;
            if let Some(handle) = handle.get() {
                handle.send(Op::Interrupt);
            }
            std::future::pending().await
        })
    }
}

#[tokio::test(start_paused = true)]
async fn an_interrupted_read_is_dropped_at_once() {
    let tool = Stuck::default();
    let tools = ToolboxTools::new(tool.clone(), Policy::new(Mode::AcceptEdits), Hooks::new());
    let config = DriverConfig::new(
        ModelProfile::native(),
        tools.defs().unwrap(),
        "You are a test.",
    )
    .with_limits(limits(10));
    let model = Scripted::new(vec![native(None, &[("toolu_1", "wait", "{}")], "tool_use")]);
    let (mut d, _) = Driver::new(config, Shared::default(), model, tools, Host(None))
        .await
        .unwrap();
    tool.handle.set(d.handle()).unwrap();
    let started = tokio::time::Instant::now();
    let end = d.run_turn(user("Wait."), &mut |_| {}).await.unwrap();
    assert_eq!(end.outcome, Outcome::Interrupted);
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    assert_eq!(*tool.dropped.lock().unwrap(), 1);
    check_log(d.log());
}

/// A stop hook that sends every reply but `accepts` back to work, and keeps the replies it was asked about.
struct Accepts {
    accepts: &'static str,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Hook for Accepts {
    fn stop<'a>(&'a self, event: &'a StopEvent<'a>) -> BoxFuture<'a, StopAction> {
        self.asked.lock().unwrap().push(event.reply.to_owned());
        let action = if event.reply == self.accepts {
            StopAction::Allow
        } else {
            StopAction::Continue("Look again.".to_owned())
        };
        Box::pin(std::future::ready(action))
    }
}

/// The page with a stop hook that lets only `accepts` end the run, and the replies the hook sees.
fn accepting(accepts: &'static str) -> (ToolboxTools<Page>, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let mut hooks = Hooks::new();
    hooks.add(Arc::new(Accepts {
        accepts,
        asked: asked.clone(),
    }));
    let tools = ToolboxTools::new(Page::default(), Policy::new(Mode::Default), hooks);
    (tools, asked)
}

#[tokio::test]
async fn a_stop_hook_sends_the_model_back_until_it_accepts() {
    let (tools, asked) = accepting("Checked.");
    let replies = vec![finished("Done."), look_call(1), finished("Checked.")];
    let (log, model, outcome) = run(tools, None, replies).await;
    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(model.left(), 0);
    assert_eq!(*asked.lock().unwrap(), ["Done.", "Checked."]);
    let sent_back = log
        .entries()
        .iter()
        .filter(|e| {
            matches!(&e.body, sarathi_log::Body::UserMessage { content, .. }
                if content.as_str().contains("Look again."))
        })
        .count();
    assert_eq!(sent_back, 1);
}

#[tokio::test]
async fn a_stop_hook_that_never_accepts_ends_the_turn_as_ran_out() {
    let (tools, asked) = accepting("Never said.");
    let replies = (0..10).map(|_| finished("Done.")).collect();
    let (_, model, outcome) = run(tools, None, replies).await;
    assert_eq!(outcome, Outcome::RanOut);
    let calls = sarathi_core::MAX_COMPLETION_REFUSALS as usize + 1;
    assert_eq!(asked.lock().unwrap().len(), calls);
    assert_eq!(model.left(), 10 - calls);
}

/// A stop hook that interrupts its own turn, never answers, and says when its future is dropped.
struct StuckStop(Stuck);

impl Hook for StuckStop {
    fn stop<'a>(&'a self, _: &'a StopEvent<'a>) -> BoxFuture<'a, StopAction> {
        let guard = OnDrop(self.0.dropped.clone());
        let handle = self.0.handle.clone();
        Box::pin(async move {
            let _guard = guard;
            handle.get().unwrap().send(Op::Interrupt);
            std::future::pending().await
        })
    }
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_drops_a_stop_hook_that_is_running() {
    let stuck = Stuck::default();
    let mut hooks = Hooks::new();
    hooks.add(Arc::new(StuckStop(stuck.clone())));
    let tools = ToolboxTools::new(Page::default(), Policy::new(Mode::Default), hooks);
    let config = DriverConfig::new(
        ModelProfile::native(),
        tools.defs().unwrap(),
        "You are a test.",
    )
    .with_limits(limits(10));
    let model = Scripted::new(vec![finished("Done.")]);
    let (mut d, _) = Driver::new(config, Shared::default(), model, tools, Host(None))
        .await
        .unwrap();
    stuck.handle.set(d.handle()).unwrap();
    let end = d.run_turn(user("Go."), &mut |_| {}).await.unwrap();
    assert_eq!(end.outcome, Outcome::Interrupted);
    assert_eq!(*stuck.dropped.lock().unwrap(), 1);
    check_log(d.log());
}

#[tokio::test]
async fn a_turn_resumed_at_its_last_answer_asks_the_stop_hook_again() {
    let mut asked_again = 0;
    for n in 1..=12 {
        let (tools, asked) = accepting("Checked.");
        let config = || {
            DriverConfig::new(
                ModelProfile::native(),
                tools.defs().unwrap(),
                "You are a test.",
            )
            .with_limits(limits(10))
        };
        let model = Scripted::new(vec![
            finished("Done."),
            finished("Checked."),
            finished("Checked."),
        ]);
        let store = Shared::default().stopping_after(n);
        let Ok((mut d, _)) = Driver::new(
            config(),
            store.clone(),
            model.clone(),
            accepting("Checked.").0,
            Host(None),
        )
        .await
        else {
            continue;
        };
        let first = d.run_turn(user("Go."), &mut |_| {}).await;
        let session = d.session();
        drop(d);
        if first.is_ok_and(|end| end.outcome == Outcome::Finished) {
            break;
        }
        let (mut again, _) = Driver::resume(
            config(),
            store.reopened(),
            session,
            model.clone(),
            tools,
            Host(None),
        )
        .await
        .unwrap();
        if !again.in_turn() {
            continue;
        }
        let calls = model.left();
        let end = again.continue_turn(&mut |_| {}).await.unwrap().unwrap();
        assert_eq!(end.outcome, Outcome::Finished, "after append {n}");
        assert_eq!(end.reply.as_deref(), Some("Checked."), "after append {n}");
        assert_eq!(asked.lock().unwrap().last().unwrap(), "Checked.");
        if model.left() == calls {
            asked_again += 1;
        }
        check_log(again.log());
    }
    assert!(asked_again > 0, "no resume ended without a model call");
}
