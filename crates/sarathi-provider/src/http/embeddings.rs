// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! The embeddings call.

use std::collections::BTreeMap;

use crate::http::client::{Client, check_redirect, read};
use crate::http::error::Error;
use crate::wire::embeddings::{self, EmbeddingsResponse};

/// An embeddings request with its gateway tags; built with the methods below.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddingsRequest {
    /// The provider-neutral request.
    pub inner: embeddings::EmbeddingsRequest,
    /// Sent to a gateway target only.
    pub tags: BTreeMap<String, String>,
}

impl EmbeddingsRequest {
    /// A request for one vector per text of `input`.
    pub fn new<T: Into<String>>(
        model: impl Into<String>,
        input: impl IntoIterator<Item = T>,
    ) -> Self {
        embeddings::EmbeddingsRequest {
            model: model.into(),
            input: input.into_iter().map(Into::into).collect(),
            dimensions: None,
        }
        .into()
    }

    /// Asks for vectors of `n` numbers, for a model that can shorten them.
    pub fn dimensions(mut self, n: u32) -> Self {
        self.inner.dimensions = Some(n);
        self
    }

    /// A tag for the gateway's usage records; never sent to a provider.
    pub fn tag(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.tags.insert(key.into(), value.into());
        self
    }
}

impl From<embeddings::EmbeddingsRequest> for EmbeddingsRequest {
    fn from(inner: embeddings::EmbeddingsRequest) -> Self {
        EmbeddingsRequest {
            inner,
            tags: BTreeMap::new(),
        }
    }
}

impl Client {
    /// One embeddings call: a vector for each input text, in input order. An Anthropic target refuses it before
    /// anything is sent.
    ///
    /// # Errors
    /// Any transport, provider or translation failure, classified (see [`Error`]). An answer without exactly one
    /// finite vector per input, all of one length, is `Malformed`.
    pub async fn embed(
        &self,
        request: impl Into<EmbeddingsRequest>,
    ) -> Result<EmbeddingsResponse, Error> {
        self.embed_inner(request.into())
            .await
            .map_err(|e| self.scrub(e))
    }

    async fn embed_inner(&self, request: EmbeddingsRequest) -> Result<EmbeddingsResponse, Error> {
        let target = self.target.translate(&request.inner.model);
        let http = embeddings::build_request(&target, &request.inner)
            .map_err(|e| Error::from_translate(e, None))?;
        let tags = self.tags(&request.tags)?;
        let resp = self.send(http, tags, Some(self.timeout), false).await?;
        let (status, retry_after, body) = read(resp, self.max_response_bytes).await?;
        check_redirect(status)?;
        embeddings::parse_response(status, &body, &request.inner)
            .map_err(|e| Error::from_translate(e, retry_after))
    }
}
