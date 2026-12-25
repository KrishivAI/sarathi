// SPDX-License-Identifier: Apache-2.0
//! The Gemini target over HTTP: the address, the key's header, and the end of a stream that has no end event.
#![cfg(feature = "server")]
#![expect(clippy::unwrap_used, reason = "test code")]

mod common;

use common::*;
use futures::StreamExt;
use sarathi_provider::types::{FinishReason, StreamEvent, Usage};
use sarathi_provider::wire::provider::ProviderKind;
use sarathi_provider::{ChatRequest, Client, Error, ErrorKind, Target};

const KEY: &str = "gemini-key-1";
const STREAM: &str = include_str!("fixtures/gemini/stream.sse");

fn client(url: &str) -> Client {
    Client::new(Target::provider(ProviderKind::Gemini, url, KEY)).unwrap()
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
async fn the_key_is_sent_in_its_header_and_not_in_the_address() {
    let s = serve(Script::json(
        200,
        include_str!("fixtures/gemini/response.json"),
    ))
    .await;
    let request = ChatRequest::new("a/b?c").user("hi");
    let answer = client(&s.url).chat(request).await.unwrap();
    assert_eq!(answer.content, "Hello there");
    assert_eq!(answer.usage, Some(usage(7, 3)));

    let raw = s.only_raw();
    let first = raw.lines().next().unwrap();
    assert!(
        first.starts_with("POST /v1beta/models/a%2Fb%3Fc:generateContent "),
        "{first}"
    );
    assert_eq!(raw.matches(KEY).count(), 1);
    let (head, _) = raw.split_once("\r\n\r\n").unwrap();
    let head = head.to_ascii_lowercase();
    assert!(head.contains(&format!("x-goog-api-key: {KEY}")), "{head}");
    assert!(!head.contains("authorization:"), "{head}");
}

#[tokio::test]
async fn a_stream_ends_when_the_body_does() {
    let s = serve(Script::sse(vec![STREAM.as_bytes().to_vec()])).await;
    let (events, error) = stream(&client(&s.url)).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(text(&events), "Hello");
    let end = StreamEvent::Done {
        finish_reason: Some(FinishReason::Stop),
        usage: Some(usage(7, 2)),
    };
    assert_eq!(events.last(), Some(&end));
    let ends = events
        .iter()
        .filter(|e| matches!(e, StreamEvent::Done { .. }));
    assert_eq!(ends.count(), 1);
}

#[tokio::test]
async fn a_stream_without_a_finish_reason_is_cut() {
    let (first, _) = STREAM.split_once("\n\n").unwrap();
    let s = serve(Script::sse(vec![format!("{first}\n\n").into_bytes()])).await;
    let (events, error) = stream(&client(&s.url)).await;
    assert_eq!(text(&events), "Hel");
    let error = error.unwrap();
    assert_eq!(error.kind, ErrorKind::Network, "{error}");
    assert!(error.retryable);
}

#[tokio::test]
async fn a_rate_limit_is_classified() {
    let s = serve(Script::json(
        429,
        include_str!("fixtures/gemini/error_429.json"),
    ))
    .await;
    let request = ChatRequest::new("m").user("hi");
    let e = client(&s.url).chat(request).await.unwrap_err();
    assert_eq!(
        (e.kind, e.status),
        (ErrorKind::RateLimited, Some(429)),
        "{e}"
    );
}
