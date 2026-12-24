// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! The embeddings call against a scripted server.

mod common;

use std::time::Duration;

use common::*;
use sarathi_provider::{Client, EmbeddingsRequest, ErrorKind, Target};

const OPENAI_EMB: &str = r#"{"model":"te3","data":[{"index":1,"embedding":[0.25]},{"index":0,"embedding":[0.5]}],"usage":{"prompt_tokens":4}}"#;

fn ab() -> EmbeddingsRequest {
    EmbeddingsRequest::new("te3", ["a", "b"])
}

#[tokio::test]
async fn gateway_embed() {
    let s = serve(Script::json(200, OPENAI_EMB)).await;
    let c = Client::new(Target::gateway(&s.url, "uf")).unwrap();
    let r = c.embed(ab().dimensions(1).tag("team", "x")).await.unwrap();
    assert_eq!(r.vectors, vec![vec![0.5], vec![0.25]]);
    assert_eq!((r.model.as_str(), r.prompt_tokens), ("te3", Some(4)));
    let sent = s.requests().remove(0);
    assert!(sent.starts_with("post /v1/embeddings "), "{sent}");
    assert!(sent.contains(r#"x-krishiv-tags: {"team":"x"}"#), "{sent}");
    assert!(sent.contains(r#""dimensions":1"#), "{sent}");
}

#[tokio::test]
async fn a_provider_never_sees_tags() {
    let s = serve(Script::json(200, OPENAI_EMB)).await;
    let c = Client::new(Target::openai_compatible(&s.url, "k")).unwrap();
    c.embed(ab().tag("team", "x")).await.unwrap();
    let sent = s.requests().remove(0);
    assert!(sent.starts_with("post /embeddings "), "{sent}");
    assert!(!sent.contains("x-krishiv-tags"), "{sent}");
}

#[tokio::test]
async fn nothing_is_sent_for_a_request_that_cannot_work() {
    let s = serve(Script::json(200, OPENAI_EMB)).await;
    let anthropic = Client::new(Target::anthropic("k").with_base_url(&s.url)).unwrap();
    let e = anthropic.embed(ab()).await.unwrap_err();
    assert_eq!((e.kind, e.retryable), (ErrorKind::InvalidRequest, false));
    let gateway = Client::new(Target::gateway(&s.url, "uf")).unwrap();
    let none: [&str; 0] = [];
    let e = gateway
        .embed(EmbeddingsRequest::new("te3", none))
        .await
        .unwrap_err();
    assert_eq!((e.kind, e.retryable), (ErrorKind::InvalidRequest, false));
    assert!(s.requests().is_empty());
}

#[tokio::test]
async fn a_vector_short_is_an_error_not_a_shorter_answer() {
    let s = serve(Script::json(200, OPENAI_EMB)).await;
    let c = Client::new(Target::gateway(&s.url, "uf")).unwrap();
    let e = c
        .embed(EmbeddingsRequest::new("te3", ["a", "b", "c"]))
        .await
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Malformed, "{e:?}");
}

#[tokio::test]
async fn an_answer_over_the_size_limit_is_refused() {
    let s = serve(Script::json(200, OPENAI_EMB)).await;
    let c = Client::new(Target::gateway(&s.url, "uf"))
        .unwrap()
        .with_max_response_bytes(20);
    let e = c.embed(ab()).await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Malformed, "{e:?}");
    assert!(e.message.contains("20 bytes"), "{e:?}");
}

#[tokio::test]
async fn an_echoed_key_is_scrubbed() {
    let body = r#"{"error":{"message":"bad key sk-very-secret-key"}}"#;
    let s = serve(Script::json(401, body)).await;
    let c = Client::new(Target::gateway(&s.url, "sk-very-secret-key")).unwrap();
    let e = c.embed(ab()).await.unwrap_err();
    assert_eq!((e.kind, e.status), (ErrorKind::Auth, Some(401)));
    assert!(!format!("{e:?} {e}").contains("very-secret"), "{e:?}");
}

#[tokio::test]
async fn a_server_that_never_answers_times_out() {
    let mut script = Script::json(200, "{}");
    script.hang = true;
    let s = serve(script).await;
    let c = Client::new(Target::gateway(&s.url, "uf"))
        .unwrap()
        .with_timeout(Duration::from_millis(150));
    let e = c.embed(ab()).await.unwrap_err();
    assert_eq!((e.kind, e.retryable), (ErrorKind::Timeout, true));
}

#[test]
fn the_capability_flag_says_who_embeds() {
    assert!(
        Target::gateway("http://127.0.0.1:1", "uf")
            .capabilities()
            .embeddings
    );
    assert!(Target::openai("k").capabilities().embeddings);
    assert!(!Target::anthropic("k").capabilities().embeddings);
}
