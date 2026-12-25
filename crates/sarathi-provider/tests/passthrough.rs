// SPDX-License-Identifier: Apache-2.0
//! The pass-through: a request and its answer cross byte for byte, with only the listed headers.
#![cfg(feature = "server")]
#![expect(clippy::unwrap_used, clippy::panic, reason = "test code")]

mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::{ANTHROPIC_CHAT, Script, Server, dead_url, serve};
use futures::StreamExt;
use sarathi_provider::http::{Client, ErrorKind, Target};
use sarathi_provider::wire::error::TranslateError;
use sarathi_provider::wire::ingress::MAX_REQUEST_BYTES;
use sarathi_provider::wire::native::API_VERSION;
use sarathi_provider::wire::passthrough::{ForwardHeaders, UsageReader, replace_model};
use sarathi_provider::wire::sse::MAX_EVENT_BYTES;
use sarathi_provider::wire::types::Usage;
use sarathi_provider::{Error, RawResponse};

const KEY: &str = "sk-marker-4711";

/// A body whose spacing, key order, number spelling, escapes and nested `model` members a rewrite would change.
const BODY: &str = r#"{ "max_tokens" : 1.0e3,
  "messages":[{"role":"user","content":[{"type":"text","text":"say \"model\": \"x\" \u00e9 / \/","cache_control":{"type":"ephemeral"}}]},
   {"role":"assistant","content":[{"type":"thinking","thinking":"hm","signature":"c2ln+/=="},{"type":"tool_use","id":"t1","name":"f","input":{"model":"inner","b":1,"a":2}}]}],
  "model" :"alias", "metadata":{"model":"nested"},"zz_unknown":[ 1,2 ] }
"#;

fn client(url: &str) -> Client {
    Client::new(Target::anthropic(KEY).with_base_url(url))
        .unwrap()
        .with_timeout(Duration::from_secs(5))
}

/// The body to its end, or to the error that ended it.
async fn read(response: RawResponse) -> (Vec<u8>, Option<Error>) {
    let mut body = response.body;
    let mut all = Vec::new();
    while let Some(chunk) = body.next().await {
        match chunk {
            Ok(chunk) => all.extend_from_slice(&chunk),
            Err(e) => {
                assert!(body.next().await.is_none(), "an error ends the body");
                return (all, Some(e));
            }
        }
    }
    (all, None)
}

async fn forward(server: &Server, headers: &ForwardHeaders) -> RawResponse {
    client(&server.url)
        .forward_messages(BODY.as_bytes().to_vec(), headers)
        .await
        .unwrap()
}

fn event_stream() -> ForwardHeaders {
    ForwardHeaders::pick([(
        "Content-Type",
        b"text/event-stream; charset=utf-8".as_slice(),
    )])
}

fn usage_of(headers: &ForwardHeaders, chunks: &[&[u8]]) -> Option<Usage> {
    let mut reader = UsageReader::new(headers);
    for chunk in chunks {
        reader.feed(chunk);
    }
    reader.finish()
}

fn native_fixture(path: &str) -> Vec<u8> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/anthropic-native");
    std::fs::read(dir.join(path)).unwrap()
}

fn message(e: &TranslateError) -> &str {
    match e {
        TranslateError::InvalidRequest(m) => m,
        other => panic!("expected an invalid request, got {other:?}"),
    }
}

#[test]
fn only_the_top_level_model_changes() {
    let out = replace_model(BODY.as_bytes(), "claude-opus-5-6").unwrap();
    let expected = BODY.replace(r#""alias""#, r#""claude-opus-5-6""#);
    assert_eq!(String::from_utf8(out).unwrap(), expected);
}

#[test]
fn the_same_model_gives_the_same_bytes() {
    let out = replace_model(BODY.as_bytes(), "alias").unwrap();
    assert_eq!(out, BODY.as_bytes());
}

#[test]
fn a_model_key_written_with_an_escape_is_found() {
    let out = replace_model(br#"{"mod\u0065l":"a","x":1}"#, "b").unwrap();
    assert_eq!(out, br#"{"mod\u0065l":"b","x":1}"#);
}

#[test]
fn the_new_model_is_escaped() {
    let out = replace_model(br#"{"model":"a"}"#, "q\"\\\n").unwrap();
    assert_eq!(out, br#"{"model":"q\"\\\n"}"#);
}

#[test]
fn a_body_without_exactly_one_model_string_is_refused() {
    for (body, expected) in [
        (r#"{"a":1}"#, "the request has no `model`"),
        (
            r#"{"model":"a","model":"b"}"#,
            "the request has more than one `model`",
        ),
        (r#"{"model":null}"#, "`model` must be a string"),
        (r#"{"model":{"model":"a"}}"#, "`model` must be a string"),
    ] {
        let e = replace_model(body.as_bytes(), "m").unwrap_err();
        assert_eq!(message(&e), expected, "{body}");
    }
    for body in [
        "",
        "[]",
        "\"model\"",
        r#"{"model":"a""#,
        r#"{"model":"a"} x"#,
    ] {
        let e = replace_model(body.as_bytes(), "m").unwrap_err();
        message(&e);
    }
}

#[test]
fn a_refused_body_is_not_repeated_in_the_error() {
    let e = replace_model(br#"{"model":"a","text":private-words}"#, "m").unwrap_err();
    assert!(!format!("{e} {e:?}").contains("private"), "{e:?}");
}

#[test]
fn a_body_over_the_limit_is_refused() {
    let mut body = br#"{"model":"a","pad":""#.to_vec();
    body.resize(MAX_REQUEST_BYTES - 2, b'x');
    body.extend_from_slice(b"\"}");
    assert_eq!(body.len(), MAX_REQUEST_BYTES);
    assert!(replace_model(&body, "a").unwrap() == body);
    body.push(b' ');
    let e = replace_model(&body, "a").unwrap_err();
    assert!(message(&e).contains("larger than"), "{e:?}");
}

#[test]
fn only_the_listed_headers_are_picked() {
    let headers = ForwardHeaders::pick([
        ("X-Api-Key", b"client-key".as_slice()),
        ("Authorization", b"Bearer client-key"),
        ("Cookie", b"session=client-key"),
        ("Anthropic-Version", b"2023-06-01"),
        ("anthropic-version", b"second"),
        ("Anthropic-Beta", b"one"),
        ("anthropic-beta", b"two,three"),
        ("Retry-After", b"bad\x01"),
        ("Request-Id", b"req_1"),
    ]);
    let set: Vec<_> = headers.iter().collect();
    assert_eq!(
        set,
        [
            ("anthropic-version", "2023-06-01"),
            ("anthropic-beta", "one,two,three"),
            ("request-id", "req_1"),
        ]
    );
    assert!(!format!("{headers:?}").contains("client-key"));
}

#[tokio::test]
async fn the_request_arrives_byte_for_byte_with_the_listed_headers() {
    let server = serve(Script::json(200, ANTHROPIC_CHAT)).await;
    let headers = ForwardHeaders::pick([
        ("x-api-key", b"client-key".as_slice()),
        ("anthropic-version", b"2099-01-01"),
        ("anthropic-beta", b"one"),
        ("anthropic-beta", b"two"),
        ("request-id", b"from-the-client"),
    ]);
    let (body, error) = read(forward(&server, &headers).await).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(body, ANTHROPIC_CHAT.as_bytes());
    assert_eq!(server.bodies(), [BODY.as_bytes()]);

    let request = server.only();
    assert!(request.starts_with("post /v1/messages http/1.1\r\n"));
    assert!(request.contains(&format!("\r\nx-api-key: {KEY}\r\n")));
    assert!(request.contains("\r\nanthropic-version: 2099-01-01\r\n"));
    assert!(request.contains("\r\nanthropic-beta: one,two\r\n"));
    assert!(!request.contains("client-key"));
    assert!(!request.contains("from-the-client"));
}

#[tokio::test]
async fn without_client_headers_the_version_of_this_crate_is_sent() {
    let server = serve(Script::json(200, ANTHROPIC_CHAT)).await;
    forward(&server, &ForwardHeaders::default()).await;
    let request = server.only();
    assert!(request.contains(&format!("\r\nanthropic-version: {API_VERSION}\r\n")));
    assert!(!request.contains("anthropic-beta"));
}

#[tokio::test]
async fn a_provider_error_is_an_answer_with_its_own_bytes() {
    let error = "{\"type\":\"error\", \"error\":{\"type\":\"rate_limit_error\",\"message\":\"slow down\"}}\n";
    let script = Script::json(429, error)
        .header("retry-after", "7")
        .header("request-id", "req_9")
        .header("set-cookie", "provider=1")
        .header("anthropic-beta", "sent-back");
    let server = serve(script).await;
    let response = forward(&server, &ForwardHeaders::default()).await;
    assert_eq!(response.status, 429);
    let set: Vec<_> = response.headers.iter().collect();
    assert_eq!(
        set,
        [
            ("content-type", "application/json"),
            ("retry-after", "7"),
            ("request-id", "req_9"),
        ]
    );
    let (body, e) = read(response).await;
    assert!(e.is_none(), "{e:?}");
    assert_eq!(body, error.as_bytes());
}

#[tokio::test]
async fn an_event_stream_arrives_byte_for_byte() {
    let sse = native_fixture("stream-thinking-tool/response.sse");
    // Cut where no event ends, in places that fall inside a line and a character.
    let parts = sse.chunks(97).map(<[u8]>::to_vec).collect();
    let server = serve(Script::sse(parts)).await;
    let response = forward(&server, &ForwardHeaders::default()).await;
    assert!(response.headers.is_event_stream());
    let mut reader = UsageReader::new(&response.headers);
    let (body, e) = read(response).await;
    assert!(e.is_none(), "{e:?}");
    assert_eq!(body, sse);
    reader.feed(&body);
    let usage = reader.finish().unwrap();
    assert_eq!(
        (usage.input_tokens, usage.output_tokens),
        (Some(20), Some(61))
    );
}

#[tokio::test]
async fn a_cut_answer_gives_its_bytes_and_then_an_error() {
    let server =
        serve(Script::sse(vec![b"event: ping\n".to_vec(), b"data: {}\n\n".to_vec()]).cut()).await;
    let (body, e) = read(forward(&server, &ForwardHeaders::default()).await).await;
    assert!(body.starts_with(b"event: ping\n"));
    let e = e.unwrap();
    assert_eq!(e.kind, ErrorKind::Network);
    assert!(e.retryable);
}

#[tokio::test]
async fn an_event_stream_that_closes_before_its_end_event_gives_an_error() {
    let ping = b"event: ping\ndata: {}\n\n".to_vec();
    let server = serve(Script::sse(vec![ping.clone()])).await;
    let (body, e) = read(forward(&server, &ForwardHeaders::default()).await).await;
    assert_eq!(body, ping);
    let e = e.unwrap();
    assert_eq!(e.kind, ErrorKind::Network);
    assert!(e.retryable);

    // An error event is an end too.
    let failed = b"event: error\ndata: {}\n\n".to_vec();
    let server = serve(Script::sse(vec![ping, failed])).await;
    let (_, e) = read(forward(&server, &ForwardHeaders::default()).await).await;
    assert!(e.is_none(), "{e:?}");
}

#[tokio::test]
async fn an_event_over_the_parser_limit_does_not_hide_a_missing_end() {
    let mut long = b"event: content_block_delta\ndata: ".to_vec();
    long.resize(long.len() + MAX_EVENT_BYTES + 1, b'x');
    long.extend_from_slice(b"\n\n");
    let server = serve(Script::sse(vec![long.clone()])).await;
    let (body, e) = read(forward(&server, &ForwardHeaders::default()).await).await;
    assert!(body == long, "the bytes changed");
    let e = e.unwrap();
    assert_eq!((e.kind, e.retryable), (ErrorKind::Network, true));

    let stop = b"event: message_stop\ndata: {}\n\n".to_vec();
    let server = serve(Script::sse(vec![long.clone(), stop.clone()])).await;
    let (body, e) = read(forward(&server, &ForwardHeaders::default()).await).await;
    assert!(body == [long, stop].concat(), "the bytes changed");
    assert!(e.is_none(), "{e:?}");
}

#[tokio::test]
async fn a_quiet_stream_times_out() {
    let server = serve(Script::sse(vec![b"event: ping\n".to_vec()]).stall()).await;
    let response = client(&server.url)
        .with_timeout(Duration::from_secs(5))
        .forward_messages(BODY.as_bytes().to_vec(), &ForwardHeaders::default())
        .await
        .unwrap();
    let mut body = response.body;
    let first = body.next().await.unwrap().unwrap();
    assert_eq!(first, b"event: ping\n".as_slice());
    // From here the clock moves by itself: no real wait, and none that a slow machine can cut short.
    tokio::time::pause();
    let e = body.next().await.unwrap().unwrap_err();
    assert_eq!(e.kind, ErrorKind::Timeout);
    assert!(body.next().await.is_none(), "an error ends the body");
}

#[tokio::test]
async fn a_redirect_is_refused_and_not_followed() {
    let target = serve(Script::json(200, ANTHROPIC_CHAT)).await;
    let script = Script::json(307, "").header("location", &format!("{}/v1/messages", target.url));
    let server = serve(script).await;
    let result = client(&server.url)
        .forward_messages(BODY.as_bytes().to_vec(), &ForwardHeaders::default())
        .await;
    let e = result.unwrap_err();
    assert_eq!((e.kind, e.status), (ErrorKind::InvalidRequest, Some(307)));
    assert!(!e.retryable);
    assert!(target.requests().is_empty());
}

#[tokio::test]
async fn a_target_that_does_not_speak_the_format_is_refused() {
    let server = serve(Script::json(200, "{}")).await;
    let client = Client::new(Target::openai_compatible(&server.url, KEY)).unwrap();
    let result = client
        .forward_messages(BODY.as_bytes().to_vec(), &ForwardHeaders::default())
        .await;
    let e = result.unwrap_err();
    assert_eq!(e.kind, ErrorKind::InvalidRequest);
    assert!(!e.retryable);
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn the_key_is_in_no_error_and_no_debug_text() {
    let url = dead_url().await;
    let client = client(&url);
    let e = client
        .forward_messages(BODY.as_bytes().to_vec(), &ForwardHeaders::default())
        .await
        .unwrap_err();
    let server = serve(Script::json(200, "{}")).await;
    let response = forward(&server, &ForwardHeaders::default()).await;
    let text = format!("{client:?} {e} {e:?} {response:?}");
    assert!(!text.contains("marker"), "{text}");
}

#[test]
fn the_debug_text_of_a_usage_reader_holds_no_answer_text() {
    for headers in [ForwardHeaders::default(), event_stream()] {
        let mut reader = UsageReader::new(&headers);
        reader.feed(b"data: {\"text\":\"private-words\"");
        assert!(!format!("{reader:?}").contains("private"));
    }
}

#[test]
fn counts_do_not_depend_on_where_the_answer_is_cut() {
    let sse = native_fixture("stream-thinking-tool/response.sse");
    let whole = usage_of(&event_stream(), &[&sse]);
    assert!(whole.is_some());
    for at in 0..=sse.len() {
        let (a, b) = sse.split_at(at);
        assert_eq!(usage_of(&event_stream(), &[a, b]), whole, "cut at {at}");
    }
    let bytes: Vec<&[u8]> = sse.chunks(1).collect();
    assert_eq!(usage_of(&event_stream(), &bytes), whole);
}

#[test]
fn a_stream_that_stops_early_reports_only_what_it_said() {
    let sse = native_fixture("stream-thinking-tool/response.sse");
    let find = |what: &[u8]| sse.windows(what.len()).position(|w| w == what).unwrap();
    // Before the first counts there are none; after them the output count is still open.
    let start = find(b"message_start");
    assert_eq!(usage_of(&event_stream(), &[&sse[..start]]), None);
    let delta = find(b"message_delta");
    let usage = usage_of(&event_stream(), &[&sse[..delta]]).unwrap();
    assert_eq!((usage.input_tokens, usage.output_tokens), (Some(20), None));
}

#[test]
fn a_reported_zero_is_not_a_missing_count() {
    let json = ForwardHeaders::default();
    let zero = br#"{"usage":{"input_tokens":3,"output_tokens":0,"cache_read_input_tokens":0}}"#;
    let usage = usage_of(&json, &[zero]).unwrap();
    assert_eq!(usage.output_tokens, Some(0));
    assert_eq!(usage.cache_read_input_tokens, Some(0));
    assert_eq!(usage.cache_write_input_tokens, None);
    assert_eq!(usage.reasoning_tokens, None);
    for none in [
        r"{}",
        r#"{"usage":null}"#,
        r#"{"usage":{}}"#,
        r#"{"usage":{"input_tokens":"3"}}"#,
        r#"{"type":"error","error":{"message":"no"}}"#,
        "<html>",
        "",
    ] {
        assert_eq!(usage_of(&json, &[none.as_bytes()]), None, "{none}");
    }
}

#[test]
fn the_tokens_of_a_compaction_are_added() {
    let body = br#"{"usage":{"input_tokens":10,"output_tokens":5,"iterations":[
        {"type":"compaction","input_tokens":100,"output_tokens":20,"cache_read_input_tokens":7},
        {"type":"message","input_tokens":10,"output_tokens":5}]}}"#;
    let usage = usage_of(&ForwardHeaders::default(), &[body]).unwrap();
    assert_eq!(usage.input_tokens, Some(110));
    assert_eq!(usage.output_tokens, Some(25));
    assert_eq!(usage.cache_read_input_tokens, Some(7));
    assert_eq!(usage.cache_write_input_tokens, None);
}
