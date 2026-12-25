// SPDX-License-Identifier: Apache-2.0
//! A client's request body, in each format: read it, estimate it, and build the request to each provider.
//! Input: a digit for the client format, then the body.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use sarathi_provider::wire::estimate::request_tokens;
use sarathi_provider::wire::ingress::parse_request;
use sarathi_provider::wire::provider::build_request;

fuzz_target!(|data: &[u8]| {
    let Some((&format, body)) = data.split_first() else {
        return;
    };
    let Ok(request) = parse_request(common::pick(common::FORMATS, format), body) else {
        return;
    };
    let _ = request_tokens(&request);
    for kind in common::KINDS {
        if let Ok(built) = build_request(&common::target(kind), &request) {
            assert!(
                serde_json::from_slice::<serde_json::Value>(&built.body).is_ok(),
                "the body sent to {} is not JSON",
                kind.as_str()
            );
        }
    }
});
