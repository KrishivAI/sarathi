// SPDX-License-Identifier: Apache-2.0
//! Agents, sessions and turns, without Node.

use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sarathi::protocol::SessionId;
use sarathi::tools::Tool;
use sarathi_binding::rules::{Reply, outcome_name};
use sarathi_binding::{Approver, Next, SessionConfig, event_json};
use serde::Serialize;

use crate::callback::Callback;
use crate::config;
use crate::errors::Fault;
use crate::permit::Permit;
use crate::tool::{Bridge, Definition};

/// Checked options, from which sessions start.
pub(crate) struct Agent {
    config: SessionConfig,
    tools: Vec<Definition>,
}

impl Agent {
    pub(crate) fn new(options: &str) -> Result<Self, Fault> {
        let (config, tools) = config::read(options)?;
        Ok(Self { config, tools })
    }

    /// Starts a session, or goes on with the one that has the id `stored`. `callbacks` are the functions of the tools,
    /// in the order of the options.
    pub(crate) async fn start(
        &self,
        callbacks: Vec<Arc<dyn Callback>>,
        permit: Option<Arc<dyn Callback>>,
        stored: Option<&str>,
    ) -> Result<Session, Fault> {
        let stored = stored.map(SessionId::from_str).transpose();
        let stored = stored.map_err(Fault::new)?;
        if callbacks.len() != self.tools.len() {
            return Err(Fault::new("a bug in sarathi: not one function per tool"));
        }
        let bridge = |(definition, callback): (&Definition, _)| {
            let definition = definition.clone();
            Box::new(Bridge {
                definition,
                callback,
            }) as Box<dyn Tool>
        };
        let tools = self.tools.iter().zip(callbacks).map(bridge).collect();
        let approver = permit.map(|callback| Arc::new(Permit(callback)) as Arc<dyn Approver>);
        let config = self.config.clone();
        let session = match stored {
            Some(id) => sarathi_binding::Session::resume(config, id, tools, approver).await,
            None => sarathi_binding::Session::start(config, tools, approver).await,
        };
        Ok(Session(Arc::new(session.map_err(Fault::new)?)))
    }
}

/// A session. A turn keeps its session alive.
pub(crate) struct Session(Arc<sarathi_binding::Session>);

impl Session {
    pub(crate) fn id(&self) -> String {
        self.0.id().to_string()
    }

    pub(crate) fn run(&self, text: &str) -> Result<Turn, Fault> {
        Ok(self.turn(self.0.run(text)?))
    }

    /// Whether the stored session ended in the middle of a turn. `run` is refused until `finish` went on with it.
    pub(crate) fn unfinished(&self) -> bool {
        self.0.unfinished()
    }

    /// Goes on with the turn that was cut short.
    pub(crate) fn finish(&self) -> Result<Turn, Fault> {
        Ok(self.turn(self.0.finish()?))
    }

    fn turn(&self, turn: Arc<sarathi_binding::Turn>) -> Turn {
        Turn {
            turn,
            session: Arc::clone(&self.0),
            closed: AtomicBool::new(false),
        }
    }

    pub(crate) fn steer(&self, text: &str) -> Result<(), Fault> {
        self.0.steer(text).map_err(Fault::new)
    }

    pub(crate) fn interrupt(&self) {
        self.0.interrupt();
    }
}

/// A turn as its reader holds it: dropping it interrupts the turn.
pub(crate) struct Turn {
    turn: Arc<sarathi_binding::Turn>,
    session: Arc<sarathi_binding::Session>,
    closed: AtomicBool,
}

/// How a turn ended, for the reader.
#[derive(Serialize)]
struct End {
    outcome: String,
    reply: Option<Box<str>>,
    unsent: Vec<sarathi::protocol::RawJson>,
}

impl Turn {
    /// The next event's JSON, or `None` after the last.
    pub(crate) async fn next(&self) -> Result<Option<String>, Fault> {
        match self.turn.next().await {
            Next::Event(event) => event_json(&event).map(Some).map_err(Fault::new),
            Next::End(Ok(_)) => Ok(None),
            Next::End(Err(error)) => Err(Fault::new(error)),
            Next::Waiting => Err(Fault::new("the turn has no end")),
        }
    }

    /// Reads the turn to its end, for its reply.
    pub(crate) async fn answer(&self) -> Result<String, Fault> {
        let mut reply = Reply::default();
        loop {
            match self.turn.next().await {
                Next::Event(event) => reply.event(event),
                Next::End(Ok(end)) => return Ok(reply.end(end.outcome, end.reply)?),
                Next::End(Err(error)) => return Err(Fault::new(error)),
                Next::Waiting => return Err(Fault::new("the turn has no end")),
            }
        }
    }

    /// The JSON of how the turn ended, or `None` while it runs.
    pub(crate) fn end(&self) -> Result<Option<String>, Fault> {
        let Some(end) = self.turn.end().transpose().map_err(Fault::new)? else {
            return Ok(None);
        };
        let end = End {
            outcome: outcome_name(end.outcome),
            reply: end.reply,
            unsent: end.unsent,
        };
        serde_json::to_string(&end).map(Some).map_err(Fault::new)
    }

    /// Asks this turn to stop, and never a later one: `run` starts no other turn before this one ended or was
    /// closed, and is called on the same thread as this.
    pub(crate) fn interrupt(&self) {
        if !self.turn.ended() && !self.closed.load(Ordering::Relaxed) {
            self.session.interrupt();
        }
    }

    /// Interrupts the turn for a reader that goes away.
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        self.session.abandon(&self.turn);
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::fake::Fake;

    fn options(replies: &Value) -> String {
        let tool = json!({"name": "count", "description": "d", "input": {"type": "object"}});
        json!({"model": {"kind": "scripted", "replies": replies}, "tools": [tool]}).to_string()
    }

    fn call() -> Value {
        json!({"type": "tool_use", "name": "count", "input": {"a": 1}})
    }

    async fn start(replies: Value, tool: Arc<Fake>, permit: Arc<Fake>) -> Session {
        let agent = Agent::new(&options(&replies)).unwrap();
        agent.start(vec![tool], Some(permit), None).await.unwrap()
    }

    fn allow() -> Arc<Fake> {
        Fake::new(|_| Some("allow".to_owned()))
    }

    /// Waits until the tool was called. Reads no events: the last one can come before the call, and a tool that never
    /// answers makes no other.
    async fn called(tool: &Fake) {
        let call = async {
            while tool.seen().is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        };
        let limit = std::time::Duration::from_secs(30);
        tokio::time::timeout(limit, call).await.unwrap();
    }

    async fn events(turn: &Turn) -> Vec<Value> {
        let mut events = Vec::new();
        while let Some(event) = turn.next().await.unwrap() {
            events.push(serde_json::from_str(&event).unwrap());
        }
        events
    }

    #[tokio::test]
    async fn a_turn_asks_calls_and_ends() {
        let tool = Fake::new(|_| Some(json!({"ok": "3 rows"}).to_string()));
        let permit = allow();
        let session = start(json!([call(), "three"]), tool.clone(), permit.clone()).await;
        let turn = session.run("how many?").unwrap();
        let events = events(&turn).await;
        let finished = events.iter().find(|e| e["type"] == "tool_finished");
        assert_eq!(finished.unwrap()["preview"], "3 rows");
        assert_eq!(events.last().unwrap()["outcome"], "finished");
        assert_eq!(tool.seen(), [r#"{"a":1}"#]);
        assert_eq!(permit.seen(), [r#"{"tool":"count","input":{"a":1}}"#]);
        let end: Value = serde_json::from_str(&turn.end().unwrap().unwrap()).unwrap();
        let expected = json!({"outcome": "finished", "reply": "three", "unsent": []});
        assert_eq!(end, expected);
    }

    #[tokio::test]
    async fn an_answer_is_the_reply_or_an_error_with_the_outcome() {
        let session = start(json!(["hi"]), Fake::new(|_| None), allow()).await;
        assert_eq!(session.run("a").unwrap().answer().await.unwrap(), "hi");
        let error = session.run("b").unwrap().answer().await.unwrap_err();
        let error: Value = serde_json::from_str(&error.json()).unwrap();
        assert_eq!(
            (&error["code"], &error["outcome"]),
            (&json!("turn"), &json!("failed"))
        );
    }

    #[tokio::test]
    async fn an_interrupt_stops_only_its_own_turn() {
        let tool = Fake::new(|_| None);
        let session = start(json!([call(), "next"]), tool.clone(), allow()).await;
        let turn = session.run("a").unwrap();
        let busy = session.run("b").err().unwrap();
        assert!(busy.json().contains(r#""code":"busy""#));
        called(&tool).await;
        turn.interrupt();
        assert_eq!(
            events(&turn).await.last().unwrap()["outcome"],
            "interrupted"
        );
        assert_eq!(tool.seen().last().unwrap(), "cancel");
        let second = session.run("c").unwrap();
        turn.interrupt();
        turn.close();
        assert_eq!(second.answer().await.unwrap(), "next");
    }

    #[tokio::test]
    async fn a_dropped_turn_makes_room_for_the_next() {
        let session = start(json!([call(), "next"]), Fake::new(|_| None), allow()).await;
        drop(session.run("a").unwrap());
        assert!(session.steer("x").is_err());
        assert!(session.run("b").is_ok());
    }

    #[tokio::test]
    async fn a_session_has_an_id_and_stops_its_running_turn() {
        let tool = Fake::new(|_| None);
        let session = start(json!([call()]), tool.clone(), allow()).await;
        assert!(!session.id().is_empty());
        let turn = session.run("a").unwrap();
        called(&tool).await;
        session.interrupt();
        let last = events(&turn).await.pop().unwrap();
        assert_eq!(last["outcome"], "interrupted");
    }

    #[tokio::test]
    async fn each_tool_needs_its_function() {
        let agent = Agent::new(&options(&json!([]))).unwrap();
        assert!(agent.start(Vec::new(), None, None).await.is_err());
    }

    fn stored(store: &std::path::Path, replies: &Value) -> Agent {
        let mut options: Value = serde_json::from_str(&options(replies)).unwrap();
        options["store"] = json!(store);
        Agent::new(&options.to_string()).unwrap()
    }

    /// Goes on with the session once the log's last owner has let go of it.
    async fn resumed(agent: &Agent, id: &str) -> Session {
        let start = std::time::Instant::now();
        loop {
            let tool = Fake::new(|_| Some(json!({"ok": "3 rows"}).to_string()));
            match agent.start(vec![tool], Some(allow()), Some(id)).await {
                Ok(session) => return session,
                Err(e) => {
                    assert!(start.elapsed().as_secs() < 30, "{}", e.json());
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            }
        }
    }

    #[test]
    fn a_turn_cut_short_is_finished_first() {
        let store = tempfile::tempdir().unwrap();
        // The end of the first runtime stands for the end of the process.
        let first = tokio::runtime::Runtime::new().unwrap();
        let (id, session) = first.block_on(async {
            let tool = Fake::new(|_| None);
            let agent = stored(store.path(), &json!([call()]));
            let started = agent.start(vec![tool.clone()], Some(allow()), None).await;
            let session = started.unwrap();
            let turn = session.run("go").unwrap();
            called(&tool).await;
            (session.id(), (session, turn))
        });
        drop(first);
        drop(session);
        let second = tokio::runtime::Runtime::new().unwrap();
        second.block_on(async {
            let agent = stored(store.path(), &json!(["done now", "next"]));
            let session = resumed(&agent, &id).await;
            assert_eq!(session.id(), id);
            assert!(session.unfinished());
            let refused = session.run("too soon").err().unwrap();
            assert!(refused.json().contains("finish it first"));
            let turn = session.finish().unwrap();
            assert_eq!(turn.answer().await.unwrap(), "done now");
            assert!(!session.unfinished());
            assert_eq!(session.run("b").unwrap().answer().await.unwrap(), "next");
            assert!(session.finish().is_err());
        });
    }

    #[tokio::test]
    async fn an_id_that_is_none_is_an_error() {
        let store = tempfile::tempdir().unwrap();
        let agent = stored(store.path(), &json!([]));
        let tool = Fake::new(|_| None);
        assert!(agent.start(vec![tool], None, Some("no id")).await.is_err());
    }
}
