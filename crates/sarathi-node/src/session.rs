// SPDX-License-Identifier: Apache-2.0
//! Agents, sessions and turns, without Node.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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

    /// Starts a session. `callbacks` are the functions of the tools, in the order of the options.
    pub(crate) async fn start(
        &self,
        callbacks: Vec<Arc<dyn Callback>>,
        permit: Option<Arc<dyn Callback>>,
    ) -> Result<Session, Fault> {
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
        let started = sarathi_binding::Session::start(self.config.clone(), tools, approver).await;
        Ok(Session(Arc::new(started.map_err(Fault::new)?)))
    }
}

/// A session. A turn keeps its session alive.
pub(crate) struct Session(Arc<sarathi_binding::Session>);

impl Session {
    pub(crate) fn id(&self) -> String {
        self.0.id().to_string()
    }

    pub(crate) fn run(&self, text: &str) -> Result<Turn, Fault> {
        Ok(Turn {
            turn: self.0.run(text)?,
            session: Arc::clone(&self.0),
            closed: AtomicBool::new(false),
        })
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
        agent.start(vec![tool], Some(permit)).await.unwrap()
    }

    fn allow() -> Arc<Fake> {
        Fake::new(|_| Some("allow".to_owned()))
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
        while tool.seen().is_empty() {
            turn.next().await.unwrap();
        }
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
        while tool.seen().is_empty() {
            turn.next().await.unwrap();
        }
        session.interrupt();
        let last = events(&turn).await.pop().unwrap();
        assert_eq!(last["outcome"], "interrupted");
    }

    #[tokio::test]
    async fn each_tool_needs_its_function() {
        let agent = Agent::new(&options(&json!([]))).unwrap();
        assert!(agent.start(Vec::new(), None).await.is_err());
    }
}
