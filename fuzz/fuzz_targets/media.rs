// SPDX-License-Identifier: Apache-2.0
//! Embeddings, images and audio: a client's request and the request built from it, a provider's answer and what the
//! client gets. Input: a digit for what to read (`READS`), a digit for its variant, then the content.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use sarathi_provider::wire::audio::{self, AudioFile, Task, TextFormat, Transcript};
use sarathi_provider::wire::provider::{HttpRequest, ProviderKind};
use sarathi_provider::wire::{embeddings, images};

const READS: [fn(u8, &[u8]); 7] = [
    embeddings_request,
    image_request,
    speech_request,
    upload,
    embeddings_answer,
    image_answer,
    transcript,
];

const TASKS: [Task; 2] = [Task::Transcription, Task::Translation];

const TEXT_FORMATS: [TextFormat; 5] = [
    TextFormat::Json,
    TextFormat::Text,
    TextFormat::VerboseJson,
    TextFormat::Srt,
    TextFormat::Vtt,
];

fuzz_target!(|data: &[u8]| {
    if let [read, variant, content @ ..] = data {
        common::pick(READS, *read)(*variant, content);
    }
});

fn assert_json(body: &[u8], what: &str) {
    assert!(
        serde_json::from_slice::<serde_json::Value>(body).is_ok(),
        "{what} is not JSON"
    );
}

fn embeddings_request(_: u8, body: &[u8]) {
    let Ok(request) = embeddings::parse_request(body) else {
        return;
    };
    for kind in common::KINDS {
        if let Ok(built) = embeddings::build_request(&common::target(kind), &request) {
            assert_json(&built.body, "an embeddings request");
        }
    }
}

fn image_request(_: u8, body: &[u8]) {
    let Ok(request) = images::parse_request(body) else {
        return;
    };
    for kind in common::KINDS {
        if let Ok(built) = images::build_request(&common::target(kind), &request) {
            assert_json(&built.body, "an image request");
        }
    }
}

fn speech_request(_: u8, body: &[u8]) {
    let Ok(request) = audio::parse_speech(body) else {
        return;
    };
    for kind in common::KINDS {
        if let Ok(built) = audio::build_speech(&common::target(kind), &request) {
            assert_json(&built.body, "a speech request");
        }
    }
}

/// The content is `name=value` lines, an empty line, the file's name on a line, then the file.
fn upload(variant: u8, content: &[u8]) {
    let mut rest = content;
    let mut line = || {
        let end = rest.iter().position(|b| *b == b'\n')?;
        let (line, tail) = rest.split_at(end);
        rest = &tail[1..];
        Some(String::from_utf8_lossy(line).into_owned())
    };
    let mut fields = Vec::new();
    while let Some(field) = line().filter(|l| !l.is_empty()) {
        let (name, value) = field.split_once('=').unwrap_or((&field, ""));
        fields.push((name.to_owned(), value.to_owned()));
    }
    let name = line().unwrap_or_default();
    let file = AudioFile::new(name, "audio/wav", rest.to_vec());
    let task = common::pick(TASKS, variant);
    let Ok(request) = audio::parse_transcription(task, &fields, file) else {
        return;
    };
    for kind in common::KINDS {
        if let Ok(built) = audio::build_transcription(&common::target(kind), &request) {
            assert_upload(&built, rest);
        }
    }
}

/// The boundary stands only between the parts, and the file is in the body as it came.
fn assert_upload(built: &HttpRequest, file: &[u8]) {
    let boundary = built
        .headers
        .iter()
        .find_map(|(_, value)| value.split_once("boundary="))
        .map(|(_, boundary)| format!("--{boundary}"))
        .expect("the content type names the boundary");
    let places: Vec<usize> = built
        .body
        .windows(boundary.len())
        .enumerate()
        .filter_map(|(at, window)| (window == boundary.as_bytes()).then_some(at))
        .collect();
    let headers = built
        .body
        .windows(b"content-disposition: form-data; ".len())
        .enumerate()
        .filter(|(at, window)| {
            *window == b"content-disposition: form-data; "
                && places.iter().any(|p| p + boundary.len() + 2 == *at)
        })
        .count();
    assert_eq!(places.len(), headers + 1, "a boundary inside a part");
    assert!(
        built
            .body
            .ends_with(format!("\r\n{boundary}--\r\n").as_bytes())
    );
    assert!(
        file.is_empty() || built.body.windows(file.len()).any(|window| window == file),
        "the file was changed"
    );
}

/// The variant is the number of inputs that were asked for.
fn embeddings_answer(variant: u8, body: &[u8]) {
    let inputs = vec!["input".to_owned(); usize::from(variant.wrapping_sub(b'0')) % 8];
    let request = embeddings::EmbeddingsRequest::new("model", inputs);
    for kind in common::KINDS {
        let target = common::target(kind);
        let Ok(answer) = embeddings::parse_response(&target, &request, 200, body) else {
            continue;
        };
        for encoding in [embeddings::Encoding::Float, embeddings::Encoding::Base64] {
            let written = embeddings::write_response(&answer, encoding).expect("it was read");
            assert_json(&written, "an embeddings answer");
        }
    }
}

fn image_answer(_: u8, body: &[u8]) {
    for kind in common::KINDS {
        if let Ok(answer) = images::parse_response(kind, 200, body) {
            let written = images::write_response(&answer).expect("it was read");
            assert_json(&written, "an image answer");
        }
    }
}

fn transcript(variant: u8, body: &[u8]) {
    let format = common::pick(TEXT_FORMATS, variant);
    let read = |body: &[u8]| {
        audio::parse_transcription_response(ProviderKind::OpenAi, format, 200, body)
            .map(|answer| answer.transcript)
    };
    let Ok(mut transcript) = read(body) else {
        return;
    };
    if matches!(transcript, Transcript::Json(..)) {
        assert_json(&transcript.render(), "a transcript");
    } else {
        assert_eq!(transcript.render(), body, "an unchanged transcript changed");
    }
    // A rewrite keeps the number of texts, even with an empty line in it.
    let mut slots = transcript.slots();
    let count = slots.len();
    for text in &mut slots {
        **text = "one\n\ntwo".to_owned();
    }
    let mut again = read(&transcript.render()).expect("a rewritten transcript is a transcript");
    assert_eq!(again.slots().len(), count, "a rewrite changed the cues");
}
