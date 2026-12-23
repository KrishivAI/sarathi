// SPDX-License-Identifier: Apache-2.0
//! What the targets share: how the first bytes of an input pick a format.
#![expect(dead_code, reason = "each target uses a part of this module")]

use sarathi_provider::wire::ingress::ClientFormat;
use sarathi_provider::wire::provider::{ProviderKind, Target};

pub const FORMATS: [ClientFormat; 3] = [
    ClientFormat::OpenAiChat,
    ClientFormat::Anthropic,
    ClientFormat::Responses,
];

pub const KINDS: [ProviderKind; 5] = [
    ProviderKind::OpenAi,
    ProviderKind::Anthropic,
    ProviderKind::Azure,
    ProviderKind::Responses,
    // Last, so the digits of the older seeds keep their meaning.
    ProviderKind::Gemini,
];

/// A digit in a seed file picks the entry with that number (`b'0'` is 48).
pub fn pick<T: Copy, const N: usize>(from: [T; N], byte: u8) -> T {
    from[usize::from(byte.wrapping_sub(b'0')) % N]
}

/// The size of the pieces a stream is cut into, 1 to 64 bytes.
pub fn piece(byte: u8) -> usize {
    usize::from(byte.wrapping_sub(b'0')) % 64 + 1
}

pub fn target(kind: ProviderKind) -> Target {
    let target = Target::new(kind, "https://provider.test", Some("k".into()), "model");
    if kind == ProviderKind::Azure {
        target.with_deployment("deployment", "2025-01-01")
    } else {
        target
    }
}
