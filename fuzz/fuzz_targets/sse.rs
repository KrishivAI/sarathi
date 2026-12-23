// SPDX-License-Identifier: Apache-2.0
//! The event-stream parser. The events do not depend on how the stream is cut, also with a small limit.
//! Input: a byte for the size of the pieces, then the stream.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use sarathi_provider::wire::sse::{SseEvent, SseParser};

fn parse(mut parser: SseParser, stream: &[u8], piece: usize) -> (Vec<SseEvent>, bool) {
    let mut events = Vec::new();
    for chunk in stream.chunks(piece) {
        events.extend(parser.feed(chunk));
    }
    (events, parser.overflowed())
}

fuzz_target!(|data: &[u8]| {
    let Some((&piece, stream)) = data.split_first() else {
        return;
    };
    let piece = common::piece(piece);
    let whole = parse(SseParser::new(), stream, stream.len().max(1));
    assert_eq!(whole, parse(SseParser::new(), stream, piece));

    // Where the limit is reached may depend on the pieces; what was read before it may not differ.
    let (limited, overflowed) = parse(SseParser::with_max_event_bytes(64), stream, piece);
    if overflowed {
        assert!(whole.0.starts_with(&limited));
    } else {
        assert_eq!(whole.0, limited);
    }
});
