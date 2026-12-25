// SPDX-License-Identifier: Apache-2.0
//! The builder: a read runs and a write is refused by default, a rule or a mode opens the write, a session resumes
//! from its store, and tools that do not fit together are build errors.

#![expect(clippy::unwrap_used, reason = "test code")]

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use sarathi::agent::anthropic;
use sarathi::agent::driver::{BoxFuture, CallFailure, ModelCaller, Received, SendContext};
use sarathi::agent::{Completion, MAX_COMPLETION_REFUSALS, ToolDef};
use sarathi::protocol::{CallId, ErrorKind, Op, Outcome, RawJson};
use sarathi::provider::Endpoint;
use sarathi::session_log::{JsonlStore, RequestParts};
use sarathi::tools::{
    BoxFuture as ToolFuture, CallContext, Effect, Mode, Rule, Scope, Tool, ToolSpec,
};
use sarathi::{AgentBuilder, BuildError};
use serde_json::{Value, json};

/// A model that gives its answers in order and counts the requests.
#[derive(Clone, Default)]
struct Scripted {
    answers: Arc<Mutex<VecDeque<Value>>>,
    bodies: Arc<Mutex<Vec<String>>>,
}

impl Scripted {
    fn new(answers: impl IntoIterator<Item = Value>) -> Self {
        Scripted {
            answers: Arc::new(Mutex::new(answers.into_iter().collect())),
            bodies: Arc::default(),
        }
    }

    fn last_body(&self) -> String {
        self.bodies.lock().unwrap().last().unwrap().clone()
    }
}

fn raw(v: &Value) -> RawJson {
    RawJson::from_string(v.to_string()).unwrap()
}

fn says(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}], "stop_reason": "end_turn"})
}

fn calls(id: &str, tool: &str) -> Value {
    json!({
        "content": [{"type": "tool_use", "id": id, "name": tool, "input": {}}],
        "stop_reason": "tool_use",
    })
}

impl ModelCaller for Scripted {
    type Prepared = Vec<u8>;

    fn protocol(&self) -> &str {
        anthropic::PROTOCOL
    }

    fn params(&self) -> RawJson {
        raw(&json!({"model": "scripted", "max_tokens": 1024}))
    }

    fn render_tools(&self, tools: &[ToolDef]) -> Result<Option<RawJson>, CallFailure> {
        anthropic::render_tools(tools)
    }

    fn result_block(&self, call: &CallId, content: &RawJson, is_error: bool) -> RawJson {
        anthropic::result_block(call, content, is_error)
    }

    fn prepare(&self, parts: &RequestParts<'_>) -> Result<(Vec<u8>, Vec<u8>), CallFailure> {
        let body = anthropic::request(parts).unwrap().body(Endpoint::Messages);
        Ok((body.clone(), body))
    }

    fn send(&self, body: Vec<u8>, _: SendContext) -> BoxFuture<'_, Result<Received, CallFailure>> {
        self.bodies
            .lock()
            .unwrap()
            .push(String::from_utf8(body).unwrap());
        let answer = match self.answers.lock().unwrap().pop_front() {
            None => Err(CallFailure::new(ErrorKind::Upstream, "script exhausted")),
            Some(mut v) => {
                v["id"] = json!("msg_01");
                v["type"] = json!("message");
                v["role"] = json!("assistant");
                v["model"] = json!("scripted");
                v["usage"] = json!({"input_tokens": 10, "output_tokens": 5});
                anthropic::answer(&raw(&v))
            }
        };
        Box::pin(std::future::ready(answer))
    }

    fn read(&self, body: &RawJson, content: Range<u32>) -> Result<Received, CallFailure> {
        let mut r = anthropic::answer(body)?;
        r.content = content;
        Ok(r)
    }
}

/// A tool that counts its runs.
struct Counted {
    spec: ToolSpec,
    ran: Arc<AtomicU32>,
}

impl Tool for Counted {
    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    fn call<'a>(
        &'a self,
        _input: &'a Value,
        _: &'a CallContext,
    ) -> ToolFuture<'a, Result<String, String>> {
        self.ran.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(Ok(format!("{} ran", self.spec.name))))
    }
}

fn look() -> (Counted, Arc<AtomicU32>) {
    let spec = ToolSpec::new("look", "shows the page", json!({"type": "object"})).read_only();
    counted(spec)
}

fn edit() -> (Counted, Arc<AtomicU32>) {
    counted(ToolSpec::new("edit", "changes the page", json!({"type": "object"})).edits())
}

fn counted(spec: ToolSpec) -> (Counted, Arc<AtomicU32>) {
    let ran = Arc::new(AtomicU32::new(0));
    (
        Counted {
            spec,
            ran: Arc::clone(&ran),
        },
        ran,
    )
}

fn user(text: &str) -> Op {
    Op::UserMessage {
        content: RawJson::string(text),
    }
}

#[tokio::test]
async fn a_read_runs_and_a_write_is_refused_by_default() {
    let model = Scripted::new([
        calls("toolu_1", "look"),
        calls("toolu_2", "edit"),
        says("done"),
    ]);
    let ((look, looks), (edit, edits)) = (look(), edit());
    let (mut agent, _handle) = AgentBuilder::new(model.clone(), "Mind the page.")
        .tool(look)
        .tool(edit)
        .build()
        .await
        .unwrap();
    let end = agent.run_turn(user("go"), &mut |_| {}).await.unwrap();

    assert_eq!(end.outcome, Outcome::Finished);
    assert_eq!(end.reply.as_deref(), Some("done"));
    assert_eq!(looks.load(Ordering::SeqCst), 1);
    assert_eq!(edits.load(Ordering::SeqCst), 0);
    let body = model.last_body();
    assert!(body.contains("Mind the page."), "{body}");
    assert!(body.contains("look ran"), "{body}");
    assert!(!body.contains("edit ran"), "{body}");
}

#[tokio::test]
async fn a_rule_or_a_mode_opens_the_write() {
    for by_rule in [true, false] {
        let model = Scripted::new([calls("toolu_1", "edit"), says("done")]);
        let (edit, edits) = edit();
        let builder = AgentBuilder::new(model, "s").tool(edit);
        let builder = if by_rule {
            builder.rule(Scope::Session, Rule::parse(Effect::Allow, "edit").unwrap())
        } else {
            builder.mode(Mode::AcceptEdits)
        };
        let (mut agent, _handle) = builder.build().await.unwrap();
        agent.run_turn(user("go"), &mut |_| {}).await.unwrap();
        assert_eq!(edits.load(Ordering::SeqCst), 1, "by rule: {by_rule}");
    }
}

#[tokio::test]
async fn a_session_resumes_from_its_store() {
    let dir = tempfile::tempdir().unwrap();
    let first = Scripted::new([says("one")]);
    let (mut agent, _handle) = AgentBuilder::new(first, "s")
        .tool(look().0)
        .store(JsonlStore::new(dir.path()))
        .build()
        .await
        .unwrap();
    agent
        .run_turn(user("first question"), &mut |_| {})
        .await
        .unwrap();
    let session = agent.session();
    drop(agent);

    let second = Scripted::new([says("two")]);
    let (mut agent, _handle) = AgentBuilder::new(second.clone(), "s")
        .tool(look().0)
        .store(JsonlStore::new(dir.path()))
        .resume(session)
        .await
        .unwrap();
    assert!(!agent.in_turn());
    let end = agent
        .run_turn(user("second question"), &mut |_| {})
        .await
        .unwrap();
    assert_eq!(end.reply.as_deref(), Some("two"));
    assert!(second.last_body().contains("first question"));
    drop(agent);

    // Another system prompt is not the same session.
    let other = AgentBuilder::new(Scripted::default(), "other")
        .tool(look().0)
        .store(JsonlStore::new(dir.path()))
        .resume(session)
        .await;
    assert!(matches!(other, Err(BuildError::Driver(_))));
}

#[tokio::test]
async fn a_name_taken_twice_is_a_build_error() {
    let built = AgentBuilder::new(Scripted::default(), "s")
        .tool(look().0)
        .tool(look().0)
        .build()
        .await;
    let Err(e @ BuildError::Tool(_)) = built else {
        panic!("expected a tool error");
    };
    // The tool error is the message, not also a source that a printed chain would repeat.
    assert_eq!(e.to_string(), "two tools are named `look`");
    assert!(std::error::Error::source(&e).is_none());
}

#[tokio::test]
async fn the_gate_needs_evidence_and_holds_a_finish_back() {
    let none = AgentBuilder::new(Scripted::default(), "s")
        .tool(look().0)
        .completion_gate()
        .build()
        .await;
    assert!(matches!(none, Err(BuildError::NoEvidence)));

    // No plan is ever made, so each finish goes back to the model until the refusals run out.
    let model = Scripted::new((0..10).map(|_| says("done")));
    let (mut seen, _) = look();
    seen.spec = seen.spec.evidence("look");
    let (mut agent, _handle) = AgentBuilder::new(model.clone(), "s")
        .tool(seen)
        .completion_gate()
        .build()
        .await
        .unwrap();
    let end = agent.run_turn(user("go"), &mut |_| {}).await.unwrap();
    assert_eq!(end.outcome, Outcome::RanOut);
    let refusals = usize::try_from(MAX_COMPLETION_REFUSALS).unwrap();
    assert_eq!(model.bodies.lock().unwrap().len(), refusals + 1);
}

#[tokio::test]
async fn the_last_completion_setting_wins() {
    #[derive(Debug)]
    struct Yes;
    impl Completion for Yes {
        fn check(&self) -> Option<String> {
            None
        }
    }
    // The gate alone would be a build error here: no tool gives evidence.
    let (mut agent, _handle) = AgentBuilder::new(Scripted::new([says("done")]), "s")
        .completion_gate()
        .completion(Arc::new(Yes))
        .build()
        .await
        .unwrap();
    let end = agent.run_turn(user("go"), &mut |_| {}).await.unwrap();
    assert_eq!(end.outcome, Outcome::Finished);
}
