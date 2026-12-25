// SPDX-License-Identifier: Apache-2.0
//! The reader that takes the usage out of an answer that is passed on unchanged, and the change of the model's name
//! in a request that is passed on.
//! Input: a digit (0: a JSON answer, 1: an event stream), a byte for the size of the pieces, then the body.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use sarathi_provider::wire::passthrough::{ForwardHeaders, UsageReader, replace_model};

fn usage(headers: &ForwardHeaders, body: &[u8], piece: usize) -> String {
    let mut reader = UsageReader::new(headers);
    for chunk in body.chunks(piece) {
        reader.feed(chunk);
    }
    format!("{:?}", reader.finish())
}

fuzz_target!(|data: &[u8]| {
    let [kind, piece, body @ ..] = data else {
        return;
    };
    let content_type: &[u8] =
        common::pick([b"application/json" as &[u8], b"text/event-stream"], *kind);
    let headers = ForwardHeaders::pick([("content-type", content_type)]);
    assert_eq!(
        usage(&headers, body, body.len().max(1)),
        usage(&headers, body, common::piece(*piece))
    );
    if let Ok(changed) = replace_model(body, "other") {
        let changed: serde_json::Value =
            serde_json::from_slice(&changed).expect("a request with another model is JSON");
        assert_eq!(changed["model"], "other");
    }
});
