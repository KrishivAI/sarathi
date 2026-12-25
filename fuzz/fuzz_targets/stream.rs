// SPDX-License-Identifier: Apache-2.0
//! A provider's event stream. The same bytes give the same events whether they come at once or in pieces, and what
//! is written to a client in any format is a well-formed event stream.
//! Input: a digit for the provider, a byte for the size of the pieces, then the stream.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use sarathi_provider::wire::error::TranslateError;
use sarathi_provider::wire::ingress::{Reply, ResponseStream};
use sarathi_provider::wire::provider::{ProviderKind, StreamDecoder};
use sarathi_provider::wire::sse::SseParser;
use sarathi_provider::wire::types::{ChatRequest, Message, Role, StreamEvent};

fn decode(
    kind: ProviderKind,
    stream: &[u8],
    piece: usize,
) -> (Vec<StreamEvent>, Option<TranslateError>) {
    let mut decoder = StreamDecoder::new(kind);
    let mut events = Vec::new();
    for chunk in stream.chunks(piece) {
        match decoder.feed(chunk) {
            Ok(more) => events.extend(more),
            Err(e) => return (events, Some(e)),
        }
        if let Some(e) = decoder.take_error() {
            return (events, Some(e));
        }
    }
    events.extend(decoder.finish());
    (events, None)
}

/// The events as text. Gemini sends no call ids, and the ones made for a stream without a `responseId` are random,
/// so they are left out of the comparison.
fn comparable(kind: ProviderKind, events: &[StreamEvent]) -> String {
    let mut events = events.to_vec();
    if kind == ProviderKind::Gemini {
        for event in &mut events {
            if let StreamEvent::ToolCallStart { id, .. } = event {
                id.clear();
            }
        }
    }
    format!("{events:?}")
}

fuzz_target!(|data: &[u8]| {
    let [kind, piece, stream @ ..] = data else {
        return;
    };
    let kind = common::pick(common::KINDS, *kind);
    let (events, error) = decode(kind, stream, stream.len().max(1));
    let (cut_events, cut_error) = decode(kind, stream, common::piece(*piece));
    assert_eq!(comparable(kind, &events), comparable(kind, &cut_events));
    assert_eq!(format!("{error:?}"), format!("{cut_error:?}"));

    let request = ChatRequest::new("model", vec![Message::text(Role::User, "hi")]);
    for format in common::FORMATS {
        let mut out = ResponseStream::new(format, Reply::new(&request, "id", 1));
        let mut written = Vec::new();
        for event in &events {
            written.extend(out.push(event));
        }
        written.extend(out.finish());
        assert!(out.finish().is_empty(), "{format:?}: written after the end");
        let mut reader = SseParser::with_max_event_bytes(usize::MAX);
        for event in reader.feed(&written) {
            assert!(
                event.data == "[DONE]"
                    || serde_json::from_str::<serde_json::Value>(&event.data).is_ok(),
                "{format:?}: an event is not JSON"
            );
        }
    }
});
