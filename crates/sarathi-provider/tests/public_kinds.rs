// SPDX-License-Identifier: Apache-2.0
//! The provider kinds are part of the public API: every build has every kind, under the same name.

use sarathi_provider::ProviderKind;

const KINDS: &[(ProviderKind, &str)] = &[
    (ProviderKind::OpenAi, "openai"),
    (ProviderKind::Anthropic, "anthropic"),
    (ProviderKind::Azure, "azure"),
    (ProviderKind::Responses, "responses"),
    (ProviderKind::Gemini, "gemini"),
];

#[test]
fn every_kind_exists_in_every_build() {
    for &(kind, name) in KINDS {
        assert_eq!(kind.as_str(), name);
        assert_eq!(ProviderKind::parse(name), Some(kind));
    }
}
