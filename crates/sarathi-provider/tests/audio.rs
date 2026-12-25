// SPDX-License-Identifier: Apache-2.0
//! Audio over HTTP: the form or the body that is really sent, and the transcript or the audio that comes back.
#![cfg(feature = "server")]
#![expect(clippy::unwrap_used, reason = "test code")]

mod common;

use std::collections::BTreeMap;

use common::*;
use sarathi_provider::wire::audio::{
    AudioFile, SpeechRequest, Task, TextFormat, TranscribeRequest, Voice,
};
use sarathi_provider::{Client, Error, ErrorKind, ProviderKind, Target};

const KEY: &str = "audio-key-1";
const AUDIO: &[u8] = b"ID3\x00\xff\r\n--\x80";

fn upload() -> TranscribeRequest {
    let file = AudioFile::new("a.mp3", "audio/mpeg", AUDIO.to_vec());
    TranscribeRequest::new(Task::Transcription, "stt-1", file)
}

fn hello() -> SpeechRequest {
    SpeechRequest::new("tts", "hello", Voice::Name("alloy".into()))
}

fn tags() -> BTreeMap<String, String> {
    BTreeMap::from([("team".to_string(), "x".to_string())])
}

fn holds(body: &[u8], part: &[u8]) -> bool {
    body.windows(part.len()).any(|w| w == part)
}

/// A script that answers with bytes of this content type.
fn audio(content_type: &str, body: &[u8]) -> Script {
    let mut script = Script::json(200, "");
    script.headers = vec![("content-type".into(), content_type.into())];
    script.parts = vec![body.to_vec()];
    script
}

/// The errors of both calls against targets of the same script.
async fn refused(target: impl Fn(&str) -> Target, script: Script) -> [Error; 2] {
    let s = serve(script.clone()).await;
    let client = Client::new(target(&s.url)).unwrap();
    let heard = client.transcribe(&upload(), &tags()).await.unwrap_err();
    let s = serve(script).await;
    let client = Client::new(target(&s.url)).unwrap();
    let spoken = client.speak(&hello(), &tags()).await.unwrap_err();
    [heard, spoken]
}

#[tokio::test]
async fn a_file_is_uploaded_byte_for_byte_and_its_transcript_comes_back() {
    let answer = r#"{"text":"hi","usage":{"input_tokens":3,"output_tokens":1}}"#;
    let s = serve(Script::json(200, answer)).await;
    let client = Client::new(Target::gateway(&s.url, KEY)).unwrap();
    let mut got = client.transcribe(&upload(), &tags()).await.unwrap();
    assert_eq!(got.transcript.slots(), ["hi"]);
    assert_eq!(got.usage.unwrap().input_tokens, Some(3));

    let r = s.only();
    assert!(r.starts_with("post /v1/audio/transcriptions "), "{r}");
    assert!(r.contains(&format!("authorization: bearer {KEY}")), "{r}");
    assert!(r.contains(r#"x-krishiv-tags: {"team":"x"}"#), "{r}");
    assert!(
        r.contains("content-type: multipart/form-data; boundary="),
        "{r}"
    );
    assert!(!r.contains("content-type: application/json"), "{r}");
    let body = &s.bodies()[0];
    assert!(holds(body, b"name=\"model\"\r\n\r\nstt-1\r\n"));
    let file = [
        &b"filename=\"a.mp3\"\r\ncontent-type: audio/mpeg\r\n\r\n"[..],
        AUDIO,
        b"\r\n--",
    ]
    .concat();
    assert!(holds(body, &file));
}

#[tokio::test]
async fn a_translation_comes_back_as_subtitles() {
    let vtt = "WEBVTT\n\n00:00.000 --> 00:01.000\nhello\n";
    let s = serve(audio("text/vtt", vtt.as_bytes())).await;
    let client = Client::new(Target::gateway(&s.url, KEY)).unwrap();
    let mut request = upload();
    request.task = Task::Translation;
    request.response_format = TextFormat::Vtt;
    let got = client.transcribe(&request, &tags()).await.unwrap();
    assert_eq!(got.transcript.render(), vtt.as_bytes());
    assert!(s.only().starts_with("post /v1/audio/translations "));
}

#[tokio::test]
async fn speech_comes_back_as_bytes_with_its_content_type() {
    let s = serve(audio("audio/wav", AUDIO)).await;
    let client = Client::new(Target::gateway(&s.url, KEY)).unwrap();
    let got = client.speak(&hello(), &tags()).await.unwrap();
    assert_eq!(
        (got.content_type.as_str(), &got.audio[..]),
        ("audio/wav", AUDIO)
    );
    let r = s.only();
    assert!(r.starts_with("post /v1/audio/speech "), "{r}");
    assert!(r.contains(r#"x-krishiv-tags: {"team":"x"}"#), "{r}");
    assert!(r.contains(r#""voice":"alloy""#), "{r}");
}

#[tokio::test]
async fn azure_gets_its_own_addresses_and_no_tags() {
    for speech in [false, true] {
        let script = if speech {
            audio("audio/mpeg", AUDIO)
        } else {
            Script::json(200, r#"{"text":"hi"}"#)
        };
        let s = serve(script).await;
        let client = Client::new(Target::azure(&s.url, "my dep", "2024-06-01", KEY)).unwrap();
        let path = if speech {
            client.speak(&hello(), &tags()).await.unwrap();
            "speech"
        } else {
            client.transcribe(&upload(), &tags()).await.unwrap();
            "transcriptions"
        };
        let r = s.only();
        let path = format!("/openai/deployments/my%20dep/audio/{path}?api-version=2024-06-01 ");
        assert!(r.contains(&path), "{r}");
        assert!(r.contains(&format!("api-key: {KEY}")), "{r}");
        assert!(!r.contains("x-krishiv-tags"), "{r}");
        assert!(!r.contains("stt-1") && !r.contains(r#""model""#), "{r}");
    }
}

#[tokio::test]
async fn what_cannot_be_asked_for_is_refused_before_anything_is_sent() {
    for kind in [
        ProviderKind::Anthropic,
        ProviderKind::Gemini,
        ProviderKind::Responses,
    ] {
        let s = serve(Script::json(200, "{}")).await;
        let client = Client::new(Target::provider(kind, &s.url, KEY)).unwrap();
        for e in [
            client.transcribe(&upload(), &tags()).await.unwrap_err(),
            client.speak(&hello(), &tags()).await.unwrap_err(),
        ] {
            assert_eq!(e.kind, ErrorKind::InvalidRequest, "{e:?}");
            assert!(e.message.contains(kind.as_str()), "{e:?}");
        }
        assert!(s.requests().is_empty());
    }
}

#[tokio::test]
async fn an_error_is_classified_and_does_not_show_the_key() {
    let body = format!(r#"{{"error":{{"message":"bad key {KEY}"}}}}"#);
    for e in refused(|url| Target::gateway(url, KEY), Script::json(401, &body)).await {
        assert_eq!((e.kind, e.status), (ErrorKind::Auth, Some(401)));
        assert!(!format!("{e:?} {e}").contains(KEY), "{e:?}");
    }
}

#[tokio::test]
async fn a_redirect_is_not_followed_and_a_large_answer_is_refused() {
    let other = serve(Script::json(200, r#"{"text":"hi"}"#)).await;
    let to = format!("{}/v1/audio/speech", other.url);
    let script = Script::json(302, "").header("location", &to);
    for e in refused(|url| Target::gateway(url, KEY), script).await {
        assert_eq!(e.status, Some(302), "{e:?}");
    }
    assert!(other.requests().is_empty());

    let s = serve(audio("audio/mpeg", &[7; 64])).await;
    let client = Client::new(Target::gateway(&s.url, KEY)).unwrap();
    let client = client.with_max_response_bytes(16);
    client.speak(&hello(), &tags()).await.unwrap_err();
}

#[tokio::test]
async fn an_answer_that_is_not_audio_is_refused() {
    let s = serve(Script::json(200, "{}")).await;
    let client = Client::new(Target::gateway(&s.url, KEY)).unwrap();
    client.speak(&hello(), &tags()).await.unwrap_err();
}
