// SPDX-License-Identifier: Apache-2.0
//! The Azure target over HTTP: the address, the key's header and the body that are really sent.
#![cfg(feature = "server")]
#![expect(clippy::unwrap_used, reason = "test code")]

mod common;

use common::*;
use futures::StreamExt;
use sarathi_provider::types::{FinishReason, StreamEvent, Usage};
use sarathi_provider::{ChatRequest, Client, Error, ErrorKind, Target};

const KEY: &str = "azure-key-1";

fn client(url: &str, deployment: &str) -> Client {
    Client::new(Target::azure(url, deployment, "2024-10-21", KEY)).unwrap()
}

async fn stream(c: &Client) -> (Vec<StreamEvent>, Option<Error>) {
    let request = ChatRequest::new("m").user("hi");
    let mut stream = Box::pin(c.chat_stream(request).await.unwrap());
    let mut events = Vec::new();
    while let Some(item) = stream.next().await {
        match item {
            Ok(event) => events.push(event),
            Err(e) => return (events, Some(e)),
        }
    }
    (events, None)
}

fn usage(input: u32, output: u32) -> Usage {
    let mut usage = Usage::default();
    usage.input_tokens = Some(input);
    usage.output_tokens = Some(output);
    usage
}

fn text(events: &[StreamEvent]) -> String {
    let mut text = String::new();
    for event in events {
        if let StreamEvent::Delta { text: more } = event {
            text.push_str(more);
        }
    }
    text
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

#[tokio::test]
async fn an_answer_and_a_stream_are_read() {
    let s = serve(Script::json(
        200,
        include_str!("fixtures/azure/response.json"),
    ))
    .await;
    let request = ChatRequest::new("m").user("hi");
    let answer = client(&s.url, "d").chat(request).await.unwrap();
    assert_eq!(answer.content, "Hello from Azure");
    assert_eq!(answer.usage, Some(usage(9, 4)));

    let body = include_bytes!("fixtures/azure/stream.sse").to_vec();
    let s = serve(Script::sse(vec![body])).await;
    let (events, error) = stream(&client(&s.url, "d")).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(text(&events), "Hello");
    let end = StreamEvent::Done {
        finish_reason: Some(FinishReason::Stop),
        usage: Some(usage(9, 2)),
    };
    assert_eq!(events.last(), Some(&end));
}

#[tokio::test]
async fn errors_are_classified() {
    let cases = [
        (
            429,
            include_str!("fixtures/azure/error_429.json"),
            ErrorKind::RateLimited,
        ),
        (
            400,
            include_str!("fixtures/azure/error_content_filter.json"),
            ErrorKind::InvalidRequest,
        ),
    ];
    for (status, body, kind) in cases {
        let s = serve(Script::json(status, body)).await;
        let request = ChatRequest::new("m").user("hi");
        let e = client(&s.url, "d").chat(request).await.unwrap_err();
        assert_eq!((e.kind, e.status), (kind, Some(status)), "{e}");
    }
}
