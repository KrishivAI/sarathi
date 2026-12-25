// SPDX-License-Identifier: Apache-2.0
//! Provider wire clients and translation (layer S1).
//!
//! Two parts, keeping the IO-free rule inside the crate: [`wire`] builds request bytes and parses response bytes and
//! SSE streams, and does no IO; [`http`] sends them (reqwest, rustls). The client does not retry, route, cache or
//! break circuits; every error says whether trying again could help (`retryable`) and for how long to wait
//! (`retry_after`). Retries, failover, the circuit breaker and the budget check are [`resilience`], built on those
//! two fields.
//!
//! For Anthropic the native call ([`Client::messages`]) is the one that keeps a turn: the request is spliced from
//! stored byte slices and the answer is kept as received, so thinking blocks, unknown block types and every escape
//! go back byte for byte. The translated `chat` path is for other providers.
//!
//! For those providers a harness keeps its turns with [`Client::chat_spliced`], whose body is spliced from slices
//! rendered once ([`wire::openai_chat`]).
//!
//! [`Client::embed`] asks an OpenAI-style API for embeddings; with the `server` feature it asks Azure OpenAI and
//! Gemini too. Anthropic has none.
//!
//! The `server` feature adds the other side, for a gateway: client requests in, answers and streams out
//! (`wire::ingress`), and the unchanged pass-through of Anthropic requests (`Client::forward_messages`).
//!
//! Derived from Ultrafast Gateway's `ufaigw-translate` and `ufaigw-client`; see `PROVENANCE.md`.

pub mod http;
pub mod resilience;
#[doc(hidden)]
pub mod wire;

pub use http::{
    Capabilities, Client, DEFAULT_MAX_RESPONSE_BYTES, Error, ErrorKind, NativeEvent, Target,
    TokenCount,
};
pub use http::{ChatRequest, EmbeddingsRequest, MAX_TAGS_BYTES};
#[cfg(feature = "server")]
pub use http::{RawBody, RawResponse};
pub use resilience::{Chain, CircuitBreaker, RetryPolicy, Slot};
/// The request and answer types of [`Client::transcribe`] and [`Client::speak`].
#[cfg(feature = "server")]
pub use wire::audio::{
    AudioFile, AudioUsage, Piece, Speech, SpeechRequest, Task, TextFormat, TranscribeRequest,
    Transcript, TranscriptAnswer, Voice,
};
pub use wire::embeddings::EmbeddingsResponse;
/// The request and answer types of [`Client::generate_images`].
#[cfg(feature = "server")]
pub use wire::images::{Image, ImageRequest, ImageResponse, ImageUsage};
pub use wire::native::{
    Assembler, CallParams, Endpoint, MessagesRequest, MessagesResponse, NativeError,
    RateLimitHeaders, SessionPrefix,
};
pub use wire::openai_chat::{ChatAnswer, ChatBody, ChatParams, TokenField};
/// The headers [`Client::forward_messages`] passes on, and those of its answer.
#[cfg(feature = "server")]
pub use wire::passthrough::ForwardHeaders;
pub use wire::provider::ProviderKind;
pub use wire::sse::SseEvent;
/// The common request and response types (re-export of [`wire::types`]).
pub use wire::types;
pub use wire::types::{ImageSource, Part, ResponseFormat, Tool, ToolCall, ToolChoice};

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
