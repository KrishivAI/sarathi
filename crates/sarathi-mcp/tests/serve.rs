// SPDX-License-Identifier: Apache-2.0
//! The server side, asked by this crate's client over an in-memory pipe.
#![expect(clippy::unwrap_used, reason = "tests")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use sarathi_mcp::{McpServer, McpService, ServeError, ServeOptions, ServerOptions};
use sarathi_tools::{
    BoxFuture, Effect, Gate, Hooks, Policy, Rule, Scope, Tool, ToolRunner, ToolSet, ToolSpec,
    Toolbox,
};
use serde_json::{Value, json};

/// Answers with its name and input; counts the runs. `slow` never ends.
struct Probe {
    name: &'static str,
    read_only: bool,
    runs: Arc<AtomicUsize>,
}

impl Tool for Probe {
    fn spec(&self) -> ToolSpec {
        let spec = ToolSpec::new(self.name, "a probe", json!({"type": "object"}));
        if self.read_only {
            spec.read_only()
        } else {
            spec
        }
    }

    fn call<'a>(&'a self, input: &'a Value) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            self.runs.fetch_add(1, Ordering::SeqCst);
            match self.name {
                "slow" => std::future::pending().await,
                "fail" => Err("no such table".to_owned()),
                "big" => Ok("x".repeat(100_000)),
                name => Ok(format!("{name} {input}")),
            }
        })
    }
}

fn runner(rules: &[&str]) -> (ToolRunner<ToolSet>, Arc<AtomicUsize>) {
    let runs = Arc::new(AtomicUsize::new(0));
    let mut set = ToolSet::new();
    for (name, read_only) in [
        ("read", true),
        ("write", false),
        ("drop", false),
        ("fail", true),
        ("big", true),
        ("slow", true),
    ] {
        set.add(Probe {
            name,
            read_only,
            runs: Arc::clone(&runs),
        })
        .unwrap();
    }
    let mut policy = Policy::default();
    for rule in rules {
        policy.add(Scope::Project, Rule::parse(Effect::Allow, rule).unwrap());
    }
    (
        ToolRunner::new(set, Gate::new(policy, None), Hooks::new()),
        runs,
    )
}

async fn client(service: McpService<ToolSet>) -> McpServer {
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let (read, write) = tokio::io::split(theirs);
    tokio::spawn(service.serve(read, write));
    McpServer::connect(ServerOptions::new("s"), tokio::io::split(ours))
        .await
        .unwrap()
}

async fn call(server: &McpServer, name: &str) -> Result<String, String> {
    let name = format!("mcp__s__{name}");
    let tool = server.tools().iter().find(|t| t.spec().name == name);
    tool.unwrap().call(&json!({"q": 1})).await
}

fn listed(server: &McpServer) -> Vec<String> {
    server.tools().iter().map(|t| t.spec().name).collect()
}

#[tokio::test]
async fn only_read_only_tools_are_served_by_default() {
    let (runner, runs) = runner(&["write", "drop"]);
    let service = McpService::new(runner, ServeOptions::new("s", "1")).unwrap();
    let server = client(service).await;
    assert_eq!(
        listed(&server),
        [
            "mcp__s__big",
            "mcp__s__fail",
            "mcp__s__read",
            "mcp__s__slow"
        ]
    );
    assert_eq!(call(&server, "read").await.unwrap(), r#"read {"q":1}"#);
    assert_eq!(call(&server, "fail").await.unwrap_err(), "no such table");
    assert!(
        call(&server, "big")
            .await
            .unwrap()
            .ends_with("[cut: too long]")
    );
    assert_eq!(runs.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_writing_tool_needs_the_opt_in_and_still_passes_the_gate() {
    let (runner, runs) = runner(&["write"]);
    let mut options = ServeOptions::new("s", "1");
    options.writing_tools = vec!["write".to_owned(), "drop".to_owned()];
    let server = client(McpService::new(runner, options).unwrap()).await;
    assert_eq!(call(&server, "write").await.unwrap(), r#"write {"q":1}"#);
    let refused = call(&server, "drop").await.unwrap_err();
    assert!(refused.contains("no one to ask"), "{refused}");
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_slow_call_ends_at_the_limit_and_calls_beyond_the_queue_are_refused() {
    let (runner, _) = runner(&[]);
    let mut options = ServeOptions::new("s", "1");
    options.call_timeout = Duration::from_millis(500);
    options.max_waiting = 0;
    let server = client(McpService::new(runner, options).unwrap()).await;
    let (first, second) = tokio::join!(call(&server, "slow"), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        call(&server, "read").await
    });
    assert!(first.unwrap_err().contains("did not finish"));
    assert!(second.unwrap_err().contains("busy"));
    // The tool set is free again.
    assert!(call(&server, "read").await.is_ok());
}

#[test]
fn an_opt_in_that_names_no_tool_is_refused() {
    let (runner, _) = runner(&[]);
    let mut options = ServeOptions::new("s", "1");
    options.writing_tools = vec!["writ".to_owned()];
    assert!(matches!(
        McpService::new(runner, options),
        Err(ServeError::UnknownTool(name)) if &*name == "writ"
    ));
}

struct Odd(&'static str, Value);
impl Toolbox for Odd {
    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec::new(self.0, "d", self.1.clone()).read_only()]
    }
    fn call<'a>(&'a mut self, _: &str, _: &Value) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(std::future::ready(Ok(String::new())))
    }
}

#[test]
fn a_tool_that_cannot_be_listed_is_refused_at_the_start() {
    let new = |toolbox: Odd| {
        let gate = Gate::new(Policy::default(), None);
        let runner = ToolRunner::new(toolbox, gate, Hooks::new());
        McpService::new(runner, ServeOptions::new("s", "1")).map(|_| ())
    };
    assert!(matches!(
        new(Odd("a b", json!({"type": "object"}))),
        Err(ServeError::Name(_))
    ));
    assert!(matches!(
        new(Odd("a", json!("text"))),
        Err(ServeError::Schema(_))
    ));
}
