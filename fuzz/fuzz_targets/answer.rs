// SPDX-License-Identifier: Apache-2.0
//! A provider's whole answer: read it, and write it in each client format.
//! Input: a digit for the provider, a byte for the status (`0` is 200), then the body.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use sarathi_provider::wire::ingress::{Reply, write_response};
use sarathi_provider::wire::provider::parse_response;
use sarathi_provider::wire::types::{ChatRequest, Message, Role};

fuzz_target!(|data: &[u8]| {
    let [kind, status, body @ ..] = data else {
        return;
    };
    let status = 200 + u16::from(status.wrapping_sub(b'0')) * 4;
    let Ok(answer) = parse_response(common::pick(common::KINDS, *kind), status, body) else {
        return;
    };
    let request = ChatRequest::new("model", vec![Message::text(Role::User, "hi")]);
    let reply = Reply::new(&request, "id", 1);
    for format in common::FORMATS {
        if let Ok(bytes) = write_response(format, &answer, &reply) {
            assert!(
                serde_json::from_slice::<serde_json::Value>(&bytes).is_ok(),
                "the {format:?} answer is not JSON"
            );
        }
    }
});
