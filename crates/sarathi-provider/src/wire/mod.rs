// SPDX-License-Identifier: Apache-2.0
//! Provider format translation. No IO.

#[cfg(feature = "server")]
pub mod audio;
pub mod classify;
#[cfg(feature = "server")]
pub mod embeddings;
/// The translation error type.
pub mod error;
#[cfg(feature = "server")]
pub mod estimate;
#[cfg(feature = "server")]
pub mod images;
#[cfg(feature = "server")]
pub mod ingress;
pub mod native;
pub mod openai_chat;
#[cfg(feature = "server")]
pub mod passthrough;
pub mod provider;
pub mod sse;
pub mod tags;
/// The provider-neutral request and response types.
pub mod types;
