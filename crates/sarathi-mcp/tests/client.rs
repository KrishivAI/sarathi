// SPDX-License-Identifier: Apache-2.0
//! The client against a scripted server on an in-memory pipe.
#![expect(clippy::unwrap_used, reason = "tests")]

use std::io::ErrorKind;
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

use sarathi_mcp::{McpError, McpServer, ServerOptions};
use sarathi_tools::{CallContext, StopSignal, ToolSet, Toolbox};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

fn tool(name: &str) -> Value {
    json!({
        "name": name,
        "description": "d".repeat(5000),
        "inputSchema": {"type": "object"},
        "annotations": {"readOnlyHint": true},
    })
}

fn cx() -> CallContext {
    CallContext::new("toolu_1".into())
}

fn usual_list() -> Value {
    json!({"result": {"tools": [
        tool("write"), tool("read"), tool("hang"), tool("fail"), tool("bad.name"),
        tool("read"),
    ]}})
}

/// Answers as a server of the legacy handshake, `listing` to `tools/list`. A call of `hang` is
/// never answered. Every method received goes to `seen`.
async fn serve(pipe: DuplexStream, listing: Value, seen: UnboundedSender<String>) {
    let (read, mut write) = tokio::io::split(pipe);
    let mut lines = BufReader::new(read).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let request: Value = serde_json::from_str(&line).unwrap();
        if let Some(method) = request["method"].as_str() {
            // Only some tests listen.
            let _ = seen.send(method.to_owned());
        }
        let Some(id) = request.get("id").cloned() else {
            continue;
        };
        let reply = match request["method"].as_str().unwrap() {
            "initialize" => json!({"result": {
                "protocolVersion": "2025-11-25",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "fake", "version": "1"},
            }}),
            "tools/list" => listing.clone(),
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

async fn connect_listing(options: ServerOptions, listing: Value) -> Result<McpServer, McpError> {
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    tokio::spawn(serve(theirs, listing, unbounded_channel().0));
    McpServer::connect(options, tokio::io::split(ours)).await
}

async fn connect(options: ServerOptions) -> McpServer {
    connect_listing(options, usual_list()).await.unwrap()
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
    let cut = format!("{}\n[cut: too long]", "d".repeat(2048));
    assert_eq!(specs[0].description, cut);
    let skipped: Vec<(&str, &str)> = server
        .skipped()
        .iter()
        .map(|s| (s.name.as_str(), s.reason))
        .collect();
    let bad_name = "the name is too long or has a character other than a-z, A-Z, 0-9, `_`, `-`";
    assert_eq!(skipped, [("bad.name", bad_name), ("read", "listed twice")]);
    assert_eq!(server.unlisted_skips(), 0);
}

#[tokio::test]
async fn what_a_server_can_make_us_keep_is_bounded() {
    let names: Vec<Value> = (0..100)
        .map(|i| json!({"name": format!("bad.{i}"), "inputSchema": {"type": "object"}}))
        .collect();
    let server = connect_listing(
        ServerOptions::new("db"),
        json!({"result": {"tools": names}}),
    )
    .await
    .unwrap();
    assert_eq!(server.skipped().len(), 32);
    assert_eq!(server.unlisted_skips(), 68);

    let error = json!({"error": {"code": -32603, "message": "e".repeat(100_000)}});
    let refused = connect_listing(ServerOptions::new("db"), error).await;
    let Err(McpError::Server { reason, .. }) = refused else {
        panic!("the listing error must be reported");
    };
    assert_eq!(reason.len(), 64 * 1024 + "\n[cut: too long]".len());
    assert!(reason.ends_with("e\n[cut: too long]"));
}

#[tokio::test]
async fn a_call_returns_text_and_a_tool_error_is_an_observation() {
    let server = connect(ServerOptions::new("db")).await;
    let mut set = ToolSet::new();
    server.add_to(&mut set).unwrap();
    // The tools alone keep the connection open.
    drop(server);

    let ok = set.call("mcp__db__read", &json!({"q": 1}), &cx()).await;
    assert_eq!(ok.unwrap(), "read {\"q\":1}\n[image omitted]");
    let failed = set.call("mcp__db__fail", &json!({}), &cx()).await;
    assert_eq!(failed.unwrap_err(), "no such table");
    let bad = set.call("mcp__db__read", &json!([1]), &cx()).await;
    assert_eq!(bad.unwrap_err(), "the input must be a JSON object");
}

#[tokio::test]
async fn a_silent_server_times_out() {
    let mut options = ServerOptions::new("db");
    options.call_timeout = Duration::from_millis(50);
    let server = connect(options).await;
    let mut set = ToolSet::new();
    server.add_to(&mut set).unwrap();
    let hung = set.call("mcp__db__hang", &json!({}), &cx()).await;
    assert_eq!(hung.unwrap_err(), "MCP server `db` did not answer in time");

    let (ours, _theirs) = tokio::io::duplex(1024);
    let mut options = ServerOptions::new("db");
    options.connect_timeout = Duration::from_millis(50);
    let silent = McpServer::connect(options, tokio::io::split(ours)).await;
    assert!(matches!(silent, Err(McpError::Timeout(name)) if name == "db"));
}

#[tokio::test]
async fn a_failed_connection_does_not_repeat_the_url() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = closed.local_addr().unwrap();
    drop(closed);
    let url = format!("http://user:pw@{address}/s3cret?key=abc");
    let failed = McpServer::http(ServerOptions::new("db"), &url, None).await;
    let Err(McpError::Server { reason, .. }) = failed else {
        panic!("nothing listens there");
    };
    assert!(reason.contains(&format!("(http://{address})")), "{reason}");
    for secret in ["pw", "s3cret", "abc"] {
        assert!(!reason.contains(secret), "{reason}");
    }
}

/// The child of the proxy test: it only tries to connect.
#[tokio::test]
#[ignore = "run by plain_http_does_not_go_through_a_proxy"]
async fn connect_to_the_address_in_the_environment() {
    let url = std::env::var("SARATHI_TEST_URL").unwrap();
    let mut options = ServerOptions::new("db");
    options.connect_timeout = Duration::from_millis(500);
    assert!(McpServer::http(options, &url, Some("t")).await.is_err());
}

/// The proxy variables are set for a child process: this one's environment cannot be changed.
#[test]
fn plain_http_does_not_go_through_a_proxy() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", server.local_addr().unwrap());
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "connect_to_the_address_in_the_environment"])
        .arg("--ignored")
        .env_clear()
        .env("SARATHI_TEST_URL", url)
        .env(
            "HTTP_PROXY",
            format!("http://{}", proxy.local_addr().unwrap()),
        )
        .status()
        .unwrap();
    assert!(status.success());
    server.set_nonblocking(true).unwrap();
    proxy.set_nonblocking(true).unwrap();
    assert!(server.accept().is_ok());
    assert_eq!(
        proxy.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(ErrorKind::WouldBlock)
    );
}

async fn until_received(seen: &mut UnboundedReceiver<String>, method: &str) {
    let wait = async { while seen.recv().await.unwrap() != method {} };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_stopped_call_returns_and_the_server_is_told_to_cancel() {
    let (sender, mut seen) = unbounded_channel();
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    tokio::spawn(serve(theirs, usual_list(), sender));
    let options = ServerOptions::new("db");
    let server = McpServer::connect(options, tokio::io::split(ours))
        .await
        .unwrap();
    let mut set = ToolSet::new();
    server.add_to(&mut set).unwrap();

    let stop = StopSignal::new();
    let running = cx().with_stop(stop.clone());
    let input = json!({});
    // Fired once the server holds the call: far inside the call timeout, so only the stop ends it.
    let (out, ()) = tokio::join!(set.call("mcp__db__hang", &input, &running), async {
        until_received(&mut seen, "tools/call").await;
        stop.fire();
    });
    assert!(out.unwrap_err().contains("effect is unknown"));
    until_received(&mut seen, "notifications/cancelled").await;

    let out = set.call("mcp__db__hang", &input, &running).await;
    assert_eq!(out.unwrap_err(), "stopped: the call was not sent");
}
