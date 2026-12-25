// SPDX-License-Identifier: Apache-2.0
//! The HTTP client: a gateway or a provider directly, `chat`, `chat_stream` and `embed`, and the Anthropic-native `messages`, `messages_stream` and `count_tokens`.

mod client;
mod embeddings;
mod error;
#[cfg(feature = "server")]
mod forward;
#[cfg(feature = "server")]
mod media;
mod native;
mod openai_chat;
mod request;
mod stream;
mod target;

pub use client::{Client, DEFAULT_MAX_RESPONSE_BYTES};
pub use embeddings::EmbeddingsRequest;
pub use error::{Error, ErrorKind};
#[cfg(feature = "server")]
pub use forward::{RawBody, RawResponse};
pub use native::{NativeEvent, TokenCount};
pub use request::{ChatRequest, MAX_TAGS_BYTES};
pub use target::{Capabilities, Target};
