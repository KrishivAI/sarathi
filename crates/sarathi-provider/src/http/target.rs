// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! Where calls go: a gateway, or a provider directly.

use std::fmt;

use crate::http::error::{Error, ErrorKind};
use crate::wire::provider::{ProviderKind, gateway_base};

const REDACTED: &str = "[redacted]";

/// What a target can do (capability flags, used where present and never required).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Capabilities {
    /// The Anthropic-native calls ([`Client::messages`](crate::Client::messages) and the rest) are available.
    pub native_messages: bool,
    /// The request bytes Sarathi sends reach the model unchanged. False for the gateway: at c9c3eaf it parses the
    /// native body and writes it again with `model` replaced, so the content is JSON-equal but escapes and number
    /// spellings may change, and an input guardrail may redact earlier turns. A caller comparing what
    /// was sent with what it stored compares JSON values, not bytes, when this is false.
    pub byte_exact_request: bool,
    /// [`Client::embed`](crate::Client::embed) is available. A gateway takes the call for any model; whether the model
    /// behind it embeds is known only from its answer.
    pub embeddings: bool,
}

impl Target {
    /// The target's [`Capabilities`].
    pub fn capabilities(&self) -> Capabilities {
        match self {
            Target::Gateway { .. } => Capabilities {
                native_messages: true,
                byte_exact_request: false,
                embeddings: true,
            },
            Target::Provider { kind, .. } => Capabilities {
                native_messages: *kind == ProviderKind::Anthropic,
                byte_exact_request: true,
                embeddings: kind.supports_embeddings(),
            },
        }
    }
}

/// Where calls go: a gateway, or a provider directly. `Debug` never prints the key.
#[derive(Clone)]
#[non_exhaustive]
pub enum Target {
    /// An Ultrafast gateway: OpenAI's
    /// wire format under `{base_url}/v1`.
    Gateway {
        /// The gateway's address.
        base_url: String,
        /// The gateway key.
        key: String,
    },
    /// A provider API, called directly. Built with [`Target::provider`] or the named constructors.
    #[non_exhaustive]
    Provider {
        /// The provider's wire format.
        kind: ProviderKind,
        /// The API's base URL.
        base_url: String,
        /// The provider API key.
        key: String,
    },
}

impl Target {
    /// `base_url` is the gateway's address; a trailing `/v1` is accepted and ignored.
    pub fn gateway(base_url: impl Into<String>, key: impl Into<String>) -> Self {
        Target::Gateway {
            base_url: base_url.into(),
            key: key.into(),
        }
    }

    /// OpenAI's API at its public address.
    pub fn openai(key: impl Into<String>) -> Self {
        Self::provider(ProviderKind::OpenAi, "https://api.openai.com/v1", key)
    }

    /// Anthropic's Messages API at its public address.
    pub fn anthropic(key: impl Into<String>) -> Self {
        Self::provider(ProviderKind::Anthropic, "https://api.anthropic.com", key)
    }

    /// Any API that speaks OpenAI's format (Groq, Mistral, OpenRouter, Ollama);
    /// `base_url` includes the version segment, e.g. `https://host/v1`.
    pub fn openai_compatible(base_url: impl Into<String>, key: impl Into<String>) -> Self {
        Self::provider(ProviderKind::OpenAi, base_url, key)
    }

    /// A provider's API at `base_url`, in `kind`'s wire format. For OpenAI's
    /// format `base_url` includes the version segment, for Anthropic's it does not.
    pub fn provider(
        kind: ProviderKind,
        base_url: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        Target::Provider {
            kind,
            base_url: base_url.into(),
            key: key.into(),
        }
    }

    /// Replaces the base URL (a proxy, a region, a test server). [`Client::new`](crate::Client::new) says which URLs
    /// it accepts.
    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        match &mut self {
            Target::Gateway { base_url, .. } | Target::Provider { base_url, .. } => {
                *base_url = url.into();
            }
        }
        self
    }

    /// Refuses a base URL that is not `https`, or `http` to this machine; with `any_http`, `http` to any host passes.
    /// Returns the parsed URL.
    pub(crate) fn check_url(&self, any_http: bool) -> Result<reqwest::Url, Error> {
        let (Target::Gateway { base_url, .. } | Target::Provider { base_url, .. }) = self;
        let refused = |shown: &str| {
            let allowed = if any_http {
                "https or http"
            } else {
                "https, or http to this machine"
            };
            let message = format!("the base URL `{shown}` must be {allowed}");
            Err(Error::new(ErrorKind::InvalidRequest, message))
        };
        let Ok(url) = reqwest::Url::parse(base_url) else {
            return refused("<not a URL>");
        };
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        match url.scheme() {
            "https" => Ok(url),
            "http" if any_http || local => Ok(url),
            _ => refused(&origin(&url)),
        }
    }

    pub(crate) fn key(&self) -> &str {
        match self {
            Target::Gateway { key, .. } | Target::Provider { key, .. } => key,
        }
    }

    pub(crate) fn is_gateway(&self) -> bool {
        matches!(self, Target::Gateway { .. })
    }

    /// The `translate` target for a call to `model`. A gateway is an
    /// OpenAI-kind target under `/v1`.
    pub(crate) fn translate(&self, model: &str) -> crate::wire::provider::Target {
        let key = |k: &str| (!k.is_empty()).then(|| k.to_string());
        match self {
            Target::Gateway { base_url, key: k } => crate::wire::provider::Target {
                kind: ProviderKind::OpenAi,
                base_url: gateway_base(base_url),
                api_key: key(k),
                model: model.to_string(),
            },
            Target::Provider {
                kind,
                base_url,
                key: k,
            } => crate::wire::provider::Target {
                kind: *kind,
                base_url: base_url.clone(),
                api_key: key(k),
                model: model.to_string(),
            },
        }
    }

    pub(crate) fn kind(&self) -> ProviderKind {
        match self {
            Target::Gateway { .. } => ProviderKind::OpenAi,
            Target::Provider { kind, .. } => *kind,
        }
    }
}

/// `scheme://host:port` of a URL; without a host even the scheme may be a user name.
fn origin(url: &reqwest::Url) -> String {
    match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{}://{host}:{port}", url.scheme()),
        (Some(host), None) => format!("{}://{host}", url.scheme()),
        (None, _) => "<a URL without a host>".to_owned(),
    }
}

/// Never prints the key.
impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Gateway { base_url, .. } => f
                .debug_struct("Gateway")
                .field("base_url", base_url)
                .field("key", &REDACTED)
                .finish(),
            Target::Provider { kind, base_url, .. } => f
                .debug_struct("Provider")
                .field("kind", kind)
                .field("base_url", base_url)
                .field("key", &REDACTED)
                .finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_leaves_this_machine_only_when_allowed() {
        // (base URL, accepted by default, accepted when http is allowed)
        for (url, default, allowed) in [
            ("https://gw.example/v1", true, true),
            ("http://localhost:8/v1", true, true),
            ("http://127.0.0.1", true, true),
            ("http://[::1]:9", true, true),
            ("http://gw:3900", false, true),
            ("http://localhost.example.com", false, true),
            ("http://localhost@example.com", false, true),
            ("ftp://localhost", false, false),
            ("localhost:3900", false, false),
            ("not a url", false, false),
            ("", false, false),
        ] {
            for target in [
                Target::gateway(url, "k"),
                Target::openai_compatible(url, "k"),
                Target::anthropic("k").with_base_url(url),
            ] {
                assert_eq!(target.check_url(false).is_ok(), default, "{url}");
                assert_eq!(target.check_url(true).is_ok(), allowed, "{url}");
            }
        }
    }

    #[test]
    fn a_refused_url_is_reported_without_its_secrets() {
        for (url, shown) in [
            (
                "http://user:pw@example.com:81/v1?key=abc#f",
                "http://example.com:81",
            ),
            ("http://user:pw@example.com/v1", "http://example.com"),
            ("user:pw", "<a URL without a host>"),
            ("//user:pw@host", "<not a URL>"),
        ] {
            let e = Target::gateway(url, "k").check_url(false).unwrap_err();
            assert_eq!(e.kind, ErrorKind::InvalidRequest);
            assert!(!e.retryable);
            let expected = format!("the base URL `{shown}` must be https, or http to this machine");
            assert_eq!(e.message, expected, "{url}");
        }
    }
}
