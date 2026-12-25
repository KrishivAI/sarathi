// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! Embeddings over HTTP for the providers the `server` feature adds, beside the OpenAI-style ones: the address, the
//! key and the vectors in the order of the texts. The OpenAI-style call has its own tests in `embed.rs`.
#![cfg(feature = "server")]
#![expect(clippy::unwrap_used, reason = "test code")]

mod common;

use common::*;
use sarathi_provider::{Client, EmbeddingsRequest, Error, ErrorKind, ProviderKind, Target};

const KEY: &str = "embed-key-1";

/// Makes the target of a test server's address.
type MakeTarget<'a> = &'a dyn Fn(&str) -> Target;

// The second text's vector comes first: `index` decides.
const OPENAI_EMB: &str = r#"{"model":"te3","data":[{"index":1,"embedding":[0.25]},{"index":0,"embedding":[0.5]}],"usage":{"prompt_tokens":4}}"#;
const GEMINI_EMB: &str = r#"{"embeddings":[{"values":[0.5]},{"values":[0.25]}]}"#;

fn two() -> EmbeddingsRequest {
    EmbeddingsRequest::new("te3", ["a", "b"]).tag("team", "x")
}

async fn refused(target: Target) -> Error {
    let client = Client::new(target).unwrap();
    client.embed(two()).await.unwrap_err()
}

#[tokio::test]
async fn a_provider_gets_its_own_address_and_no_tags() {
    let azure = |url: &str| Target::azure(url, "my embed", "2024-10-21", KEY);
    let openai = |url: &str| Target::openai_compatible(url, KEY);
    let gemini = |url: &str| Target::provider(ProviderKind::Gemini, url, KEY);
    let cases: [(MakeTarget<'_>, &str, &str, &str); 3] = [
        (
            &openai,
            OPENAI_EMB,
            "/embeddings ",
            "authorization: bearer ",
        ),
        (
            &azure,
            OPENAI_EMB,
            "/openai/deployments/my%20embed/embeddings?api-version=2024-10-21 ",
            "api-key: ",
        ),
        (
            &gemini,
            GEMINI_EMB,
            "/models/te3:batchembedcontents ",
            "x-goog-api-key: ",
        ),
    ];
    for (target, body, path, key) in cases {
        let s = serve(Script::json(200, body)).await;
        let client = Client::new(target(&s.url)).unwrap();
        let answer = client.embed(two()).await.unwrap();
        assert_eq!(answer.vectors, [[0.5], [0.25]], "{path}");

        let r = s.only();
        let first = r.lines().next().unwrap();
        assert!(first.contains(path), "{first}");
        assert!(!first.contains(KEY), "{first}");
        assert!(r.contains(&format!("{key}{KEY}")), "{r}");
        assert!(!r.contains("x-krishiv-tags"), "{r}");
    }
}

#[tokio::test]
async fn a_provider_without_embeddings_is_refused_before_anything_is_sent() {
    for kind in [ProviderKind::Anthropic, ProviderKind::Responses] {
        let s = serve(Script::json(200, OPENAI_EMB)).await;
        let e = refused(Target::provider(kind, &s.url, KEY)).await;
        assert_eq!(e.kind, ErrorKind::InvalidRequest, "{e:?}");
        assert!(s.requests().is_empty());
    }
}

#[tokio::test]
async fn an_error_is_classified_and_does_not_show_the_key() {
    let body = format!(r#"{{"error":{{"message":"bad key {KEY}"}}}}"#);
    let s = serve(Script::json(401, &body)).await;
    let e = refused(Target::gateway(&s.url, KEY)).await;
    assert_eq!((e.kind, e.status), (ErrorKind::Auth, Some(401)));
    assert!(!format!("{e:?} {e}").contains(KEY), "{e:?}");

    let s = serve(Script::json(503, "{}").header("retry-after", "5")).await;
    let e = refused(Target::gateway(&s.url, KEY)).await;
    assert!(e.retryable, "{e:?}");
    assert_eq!(e.retry_after, Some(std::time::Duration::from_secs(5)));
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let other = serve(Script::json(200, OPENAI_EMB)).await;
    let to = format!("{}/v1/embeddings", other.url);
    let s = serve(Script::json(302, "").header("location", &to)).await;
    let e = refused(Target::gateway(&s.url, KEY)).await;
    assert_eq!(e.status, Some(302));
    assert!(other.requests().is_empty());
}
