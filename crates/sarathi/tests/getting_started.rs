// SPDX-License-Identifier: Apache-2.0
//! The Rust in `docs/getting-started.md` is copied from `examples/offline_agent.rs`, which is compiled and run. This
//! keeps the copy exact.

#[test]
fn every_rust_block_of_the_guide_is_in_the_offline_example() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let guide = std::fs::read_to_string(dir.join("../../docs/getting-started.md")).unwrap();
    let example = std::fs::read_to_string(dir.join("examples/offline_agent.rs")).unwrap();
    let blocks: Vec<&str> = guide
        .split("```rust\n")
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap_or_default())
        .collect();
    assert!(!blocks.is_empty());
    for block in blocks {
        assert!(example.contains(block), "not in offline_agent.rs:\n{block}");
    }
}
