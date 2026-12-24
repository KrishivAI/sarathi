// SPDX-License-Identifier: Apache-2.0
//! The server side, asked by this crate's client over an in-memory pipe.
#![expect(clippy::unwrap_used, reason = "tests")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use sarathi_mcp::{McpServer, McpService, ServeError, ServeOptions, ServerOptions};
use sarathi_tools::{
    BoxFuture, CallContext, Effect, Gate, Hooks, Policy, Rule, Scope, Tool, ToolRunner, ToolSet,
    ToolSpec, Toolbox,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Notify;

/// Answers with its name and input; counts the runs. `slow` says it runs and never ends.
struct Probe {
    name: &'static str,
    read_only: bool,
    runs: Arc<AtomicUsize>,
    slow_runs: Arc<Notify>,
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

    fn call<'a>(
        &'a self,
        input: &'a Value,
        _: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            self.runs.fetch_add(1, Ordering::SeqCst);
            match self.name {
                "slow" => {
                    self.slow_runs.notify_one();
                    std::future::pending().await
                }
                "fail" => Err("no such table".to_owned()),
                "big" => Ok("x".repeat(100_000)),
                name => Ok(format!("{name} {input}")),
            }
        })
    }
}

fn runner(rules: &[&str]) -> (ToolRunner<ToolSet>, Arc<AtomicUsize>) {
    runner_signalling(rules, &Arc::new(Notify::new()))
}

fn runner_signalling(
    rules: &[&str],
    slow_runs: &Arc<Notify>,
) -> (ToolRunner<ToolSet>, Arc<AtomicUsize>) {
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
            slow_runs: Arc::clone(slow_runs),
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

/// Calls a tool with hand-written messages, so the client's own limits do not apply.
async fn raw_call(service: McpService<ToolSet>, name: &str) -> Value {
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let (read, write) = tokio::io::split(theirs);
    tokio::spawn(service.serve(read, write));
    let (read, mut write) = tokio::io::split(ours);
    let messages = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "raw", "version": "1"},
        }}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": name}}),
    ];
    for message in messages {
        write
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }
    let mut lines = BufReader::new(read).lines();
    loop {
        let line = lines.next_line().await.unwrap().unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        if answer["id"] == 2 {
            return answer["result"].clone();
        }
    }
}

async fn call(server: &McpServer, name: &str) -> Result<String, String> {
    let name = format!("mcp__s__{name}");
    let tool = server.tools().iter().find(|t| t.spec().name == name);
    let cx = CallContext::new("toolu_1".into());
    tool.unwrap().call(&json!({"q": 1}), &cx).await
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
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn results_and_errors_are_cut_by_the_server() {
    let cut = |text: String| format!("{}\n[cut: too long]", &text[..64 * 1024]);
    let service = || McpService::new(runner(&[]).0, ServeOptions::new("s", "1")).unwrap();

    let result = raw_call(service(), "big").await;
    assert_eq!(result["content"][0]["text"], cut("x".repeat(100_000)));

    let name = "n".repeat(100_000);
    let refused = raw_call(service(), &name).await;
    assert_eq!(refused["isError"], true);
    assert_eq!(
        refused["content"][0]["text"],
        cut(format!("unknown tool `{name}`"))
    );
}

#[tokio::test]
async fn a_writing_tool_needs_the_opt_in_and_still_passes_the_gate() {
    let (runner, runs) = runner(&["write"]);
    let mut options = ServeOptions::new("s", "1");
    options.writing_tools = vec!["write".to_owned(), "drop".to_owned()];
    let server = client(McpService::new(runner, options).unwrap()).await;
    assert_eq!(call(&server, "write").await.unwrap(), r#"write {"q":1}"#);
    let refused = call(&server, "drop").await.unwrap_err();
    assert_eq!(
        refused,
        "`drop` needs permission and there is no one to ask"
    );
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

// The clock is paused: it moves only when every task is idle, so the limit cannot pass before the
// second call is answered.
#[tokio::test(start_paused = true)]
async fn a_slow_call_ends_at_the_limit_and_calls_beyond_the_queue_are_refused() {
    let slow_runs = Arc::new(Notify::new());
    let (runner, _) = runner_signalling(&[], &slow_runs);
    let mut options = ServeOptions::new("s", "1");
    options.call_timeout = Duration::from_millis(500);
    options.max_waiting = 0;
    let server = client(McpService::new(runner, options).unwrap()).await;
    let (first, second) = tokio::join!(call(&server, "slow"), async {
        slow_runs.notified().await;
        call(&server, "read").await
    });
    assert_eq!(
        first.unwrap_err(),
        "the call did not finish in time; its effect is unknown"
    );
    assert_eq!(second.unwrap_err(), "the server is busy; try again later");
    // The tool set is free again.
    assert_eq!(call(&server, "read").await.unwrap(), r#"read {"q":1}"#);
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
    fn call<'a>(
        &'a mut self,
        _: &str,
        _: &Value,
        _: &CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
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
        Err(ServeError::Name(name)) if &*name == "a b"
    ));
    assert!(matches!(
        new(Odd("a", json!("text"))),
        Err(ServeError::Schema(name)) if &*name == "a"
    ));
}
