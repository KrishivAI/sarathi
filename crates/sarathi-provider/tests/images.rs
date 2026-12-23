// SPDX-License-Identifier: Apache-2.0
//! Image generation over HTTP: the address, the headers and the body that are really sent, and the images that come
//! back.
#![cfg(feature = "server")]
#![expect(clippy::unwrap_used, reason = "test code")]

mod common;

use std::collections::BTreeMap;

use common::*;
use sarathi_provider::wire::images::ImageRequest;
use sarathi_provider::{Client, Error, ErrorKind, ProviderKind, Target};

const KEY: &str = "image-key-1";
const ANSWER: &str =
    r#"{"created":17,"data":[{"b64_json":"AAAA"}],"usage":{"input_tokens":3,"output_tokens":9}}"#;

fn cat() -> ImageRequest {
    let mut request = ImageRequest::new("img-1", "a cat");
    request.size = Some("1024x1024".into());
    request
}

fn tags() -> BTreeMap<String, String> {
    BTreeMap::from([("team".to_string(), "x".to_string())])
}

async fn refused(target: Target) -> Error {
    let client = Client::new(target).unwrap();
    client.generate_images(&cat(), &tags()).await.unwrap_err()
}

#[tokio::test]
async fn a_gateway_gets_the_tags_and_the_images_come_back() {
    let s = serve(Script::json(200, ANSWER)).await;
    let client = Client::new(Target::gateway(&s.url, KEY)).unwrap();
    let answer = client.generate_images(&cat(), &tags()).await.unwrap();
    assert_eq!(answer.created, Some(17));
    assert_eq!(answer.images.len(), 1);
    assert_eq!(answer.images[0].b64_json.as_deref(), Some("AAAA"));
    assert_eq!(answer.usage.unwrap().output_tokens, Some(9));

    let r = s.only();
    assert!(r.starts_with("post /v1/images/generations "), "{r}");
    assert!(r.contains(&format!("authorization: bearer {KEY}")), "{r}");
    assert!(r.contains(r#"x-krishiv-tags: {"team":"x"}"#), "{r}");
    assert!(r.contains(r#""model":"img-1""#), "{r}");
    assert!(r.contains(r#""size":"1024x1024""#), "{r}");
}

#[tokio::test]
async fn azure_gets_its_own_address_and_no_tags() {
    let s = serve(Script::json(200, ANSWER)).await;
    let target = Target::azure(&s.url, "my img", "2025-04-01-preview", KEY);
    let client = Client::new(target).unwrap();
    client.generate_images(&cat(), &tags()).await.unwrap();
    let r = s.only();
    let path = "/openai/deployments/my%20img/images/generations?api-version=2025-04-01-preview ";
    assert!(r.contains(path), "{r}");
    assert!(r.contains(&format!("api-key: {KEY}")), "{r}");
    assert!(!r.contains("x-krishiv-tags"), "{r}");
    assert!(!r.contains("img-1"), "{r}");
}

#[tokio::test]
async fn what_cannot_be_asked_for_is_refused_before_anything_is_sent() {
    for kind in [
        ProviderKind::Anthropic,
        ProviderKind::Gemini,
        ProviderKind::Responses,
    ] {
        let s = serve(Script::json(200, ANSWER)).await;
        let e = refused(Target::provider(kind, &s.url, KEY)).await;
        assert_eq!(e.kind, ErrorKind::InvalidRequest, "{e:?}");
        assert!(e.message.contains(kind.as_str()), "{e:?}");
        assert!(s.requests().is_empty());
    }
    let s = serve(Script::json(200, ANSWER)).await;
    let client = Client::new(Target::gateway(&s.url, KEY)).unwrap();
    let empty = ImageRequest::new("img-1", "");
    let e = client.generate_images(&empty, &tags()).await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::InvalidRequest, "{e:?}");
    assert!(s.requests().is_empty());
}

#[tokio::test]
async fn an_error_is_classified_and_does_not_show_the_key() {
    let body = format!(r#"{{"error":{{"message":"bad key {KEY}"}}}}"#);
    let s = serve(Script::json(401, &body)).await;
    let e = refused(Target::gateway(&s.url, KEY)).await;
    assert_eq!((e.kind, e.status), (ErrorKind::Auth, Some(401)));
    assert!(!format!("{e:?} {e}").contains(KEY), "{e:?}");
}

#[tokio::test]
async fn a_redirect_is_not_followed_and_a_large_answer_is_refused() {
    let other = serve(Script::json(200, ANSWER)).await;
    let to = format!("{}/v1/images/generations", other.url);
    let s = serve(Script::json(302, "").header("location", &to)).await;
    let e = refused(Target::gateway(&s.url, KEY)).await;
    assert_eq!(e.status, Some(302));
    assert!(other.requests().is_empty());

    let s = serve(Script::json(200, ANSWER)).await;
    let client = Client::new(Target::gateway(&s.url, KEY)).unwrap();
    let client = client.with_max_response_bytes(16);
    client.generate_images(&cat(), &tags()).await.unwrap_err();
}
