// SPDX-License-Identifier: Apache-2.0
//! An `http` base URL is reached directly, whatever proxy the environment names.

mod common;

use std::io::ErrorKind;
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

use common::*;
use sarathi_provider::{ChatRequest, Client, Target};

/// The child of the test below, which sets its environment.
#[tokio::test]
#[ignore = "run by http_is_reached_directly"]
async fn call_over_http() {
    let request = || ChatRequest::new("m").user("hi");
    for client in [Client::new, Client::new_allowing_http] {
        let server = serve(Script::json(200, OPENAI_CHAT)).await;
        let answer = client(Target::gateway(&server.url, "k"))
            .unwrap()
            .with_timeout(Duration::from_secs(5))
            .chat(request())
            .await;
        assert!(answer.is_ok(), "{answer:?}");
    }
    // Another host: the name never resolves, so only a proxy could answer.
    let other = Client::new_allowing_http(Target::gateway("http://gateway.invalid:3900", "k"))
        .unwrap()
        .with_timeout(Duration::from_secs(2));
    assert!(other.chat(request()).await.is_err());
}

/// The proxy variables are set for a child process: this one's environment cannot be changed.
#[test]
fn http_is_reached_directly() {
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", proxy.local_addr().unwrap());
    let mut child = Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", "call_over_http", "--ignored"]);
    for name in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        child.env(name, &address);
    }
    // Each of these would turn the variables above off.
    for name in ["NO_PROXY", "no_proxy", "REQUEST_METHOD"] {
        child.env_remove(name);
    }
    let output = child.output().unwrap();
    proxy.set_nonblocking(true).unwrap();
    assert_eq!(
        proxy.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(ErrorKind::WouldBlock)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    // The count: a filter that matches no test succeeds as well.
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
