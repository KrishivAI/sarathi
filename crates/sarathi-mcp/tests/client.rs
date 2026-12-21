// SPDX-License-Identifier: Apache-2.0
//! The client against a scripted server on an in-memory pipe.
#![expect(clippy::unwrap_used, reason = "tests")]

use std::time::Duration;

use sarathi_mcp::{McpError, McpServer, ServerOptions};
use sarathi_tools::{ToolSet, Toolbox};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

fn tool(name: &str) -> Value {
    json!({
        "name": name,
        "description": "d".repeat(5000),
        "inputSchema": {"type": "object"},
        "annotations": {"readOnlyHint": true},
    })
}

/// Answers as a server of the legacy handshake. A call of `hang` is never answered.
async fn serve(pipe: DuplexStream) {
    let (read, mut write) = tokio::io::split(pipe);
    let mut lines = BufReader::new(read).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let request: Value = serde_json::from_str(&line).unwrap();
        let Some(id) = request.get("id").cloned() else {
            continue;
        };
        let reply = match request["method"].as_str().unwrap() {
            "initialize" => json!({"result": {
                "protocolVersion": "2025-11-25",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "fake", "version": "1"},
            }}),
            "tools/list" => json!({"result": {"tools": [
                tool("write"), tool("read"), tool("hang"), tool("fail"), tool("bad.name"),
                tool("read"),
            ]}}),
            "tools/call" => match request["params"]["name"].as_str().unwrap() {
                "hang" => continue,
                "fail" => json!({"result": {
                    "isError": true,
                    "content": [{"type": "text", "text": "no such table"}],
                }}),
                name => json!({"result": {"content": [
                    {"type": "text", "text": format!("{name} {}", request["params"]["arguments"])},
                    {"type": "image", "data": "aGk=", "mimeType": "image/png"},
                ]}}),
            },
            _ => json!({"error": {"code": -32601, "message": "method not found"}}),
        };
        let mut reply = reply;
        reply["jsonrpc"] = json!("2.0");
        reply["id"] = id;
        let line = format!("{reply}\n");
        if write.write_all(line.as_bytes()).await.is_err() {
            break;
        }
    }
}

async fn connect(options: ServerOptions) -> McpServer {
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    tokio::spawn(serve(theirs));
    McpServer::connect(options, tokio::io::split(ours))
        .await
        .unwrap()
}

#[tokio::test]
async fn tools_are_writes_unless_the_caller_says_otherwise() {
    let mut options = ServerOptions::new("db");
    options.read_only = vec!["read".to_owned()];
    let server = connect(options).await;
    let mut set = ToolSet::new();
    server.add_to(&mut set).unwrap();

    let specs = set.tools();
    let seen: Vec<(&str, bool)> = specs
        .iter()
        .map(|s| (s.name.as_str(), s.read_only))
        .collect();
    assert_eq!(
        seen,
        [
            ("mcp__db__fail", false),
            ("mcp__db__hang", false),
            ("mcp__db__read", true),
            ("mcp__db__write", false),
        ]
    );
    assert!(specs[0].description.len() < 2100);
    let skipped: Vec<&str> = server.skipped().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(skipped, ["bad.name", "read"]);
}

#[tokio::test]
async fn a_call_returns_text_and_a_tool_error_is_an_observation() {
    let server = connect(ServerOptions::new("db")).await;
    let mut set = ToolSet::new();
    server.add_to(&mut set).unwrap();
    // The tools alone keep the connection open.
    drop(server);

    let ok = set.call("mcp__db__read", &json!({"q": 1})).await;
    assert_eq!(ok.unwrap(), "read {\"q\":1}\n[image omitted]");
    let failed = set.call("mcp__db__fail", &json!({})).await;
    assert_eq!(failed.unwrap_err(), "no such table");
    let bad = set.call("mcp__db__read", &json!([1])).await;
    assert_eq!(bad.unwrap_err(), "the input must be a JSON object");
}

#[tokio::test]
async fn a_silent_server_times_out() {
    let mut options = ServerOptions::new("db");
    options.call_timeout = Duration::from_millis(50);
    let server = connect(options).await;
    let mut set = ToolSet::new();
    server.add_to(&mut set).unwrap();
    let hung = set.call("mcp__db__hang", &json!({})).await;
    assert!(hung.unwrap_err().contains("did not answer in time"));

    let (ours, _theirs) = tokio::io::duplex(1024);
    let mut options = ServerOptions::new("db");
    options.connect_timeout = Duration::from_millis(50);
    let silent = McpServer::connect(options, tokio::io::split(ours)).await;
    assert!(matches!(silent, Err(McpError::Timeout(_))));
}
