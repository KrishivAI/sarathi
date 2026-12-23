// SPDX-License-Identifier: Apache-2.0
//! The Azure target over HTTP: the address, the key's header and the body that are really sent.
#![cfg(feature = "server")]
#![expect(clippy::unwrap_used, reason = "test code")]

mod common;

use common::*;
use sarathi_provider::{ChatRequest, Client, ErrorKind, Target};

const KEY: &str = "azure-key-1";

fn client(url: &str, deployment: &str) -> Client {
    Client::new(Target::azure(url, deployment, "2024-10-21", KEY)).unwrap()
}

#[tokio::test]
async fn a_chat_goes_to_the_deployment_with_the_key_in_its_own_header() {
    let s = serve(Script::json(200, OPENAI_CHAT)).await;
    let request = ChatRequest::new("m").user("hi");
    client(&s.url, "my chat").chat(request).await.unwrap();

    let raw = s.only_raw();
    let first = raw.lines().next().unwrap();
    assert!(
        first.starts_with(
            "POST /openai/deployments/my%20chat/chat/completions?api-version=2024-10-21 "
        ),
        "{first}"
    );
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    let head = head.to_ascii_lowercase();
    assert!(head.contains(&format!("api-key: {KEY}")), "{head}");
    assert!(!head.contains("authorization:"), "{head}");
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body.get("model"), None);
    assert_eq!(body["messages"][0]["content"], "hi");
}

#[tokio::test]
async fn a_deployment_that_would_leave_its_path_sends_nothing() {
    for deployment in ["", ".", ".."] {
        // Nothing listens there: a call that got as far as the network would be `Network`.
        let e = client("http://127.0.0.1:1", deployment)
            .chat(ChatRequest::new("m").user("hi"))
            .await
            .unwrap_err();
        assert_eq!(e.kind, ErrorKind::InvalidRequest, "{deployment:?}: {e}");
    }
}
