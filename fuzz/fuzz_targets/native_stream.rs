// SPDX-License-Identifier: Apache-2.0
//! The reader that builds one message from a Messages stream. The result does not depend on how the stream is cut.
//! Input: a byte for the size of the pieces, then the stream.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use sarathi_provider::wire::native::Assembler;

/// More than `-max_len`, so that the limit is not what is tested.
const MAX_STREAM: usize = 4 * 1024 * 1024;

fn assemble(stream: &[u8], piece: usize) -> String {
    let mut assembler = Assembler::new(MAX_STREAM);
    for chunk in stream.chunks(piece) {
        if let Err(e) = assembler.feed(chunk) {
            return format!("{e:?}");
        }
    }
    format!("{:?}", assembler.finish())
}

fuzz_target!(|data: &[u8]| {
    let Some((&piece, stream)) = data.split_first() else {
        return;
    };
    assert_eq!(
        assemble(stream, stream.len().max(1)),
        assemble(stream, common::piece(piece))
    );
});
