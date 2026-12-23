// SPDX-License-Identifier: Apache-2.0
//! The calls beside chat: embeddings.
//!
//! They go through the HTTP client of the [`Client`]. A client of your own
//! ([`Client::with_http`]) must not follow redirects: they would carry the
//! key and the request to another host.

use std::collections::BTreeMap;

use crate::http::client::{Client, check_redirect, read};
use crate::http::error::Error;
use crate::wire::embeddings::{self, EmbeddingsRequest, EmbeddingsResponse};

impl Client {
    /// The vectors of the request's texts, in their order. `tags` go to a
    /// gateway only, as with [`chat`](Client::chat).
    ///
    /// # Errors
    /// Any transport, provider or translation failure, classified (see
    /// [`Error`]); `Unsupported` for a provider without embeddings, before
    /// anything is sent.
    pub async fn embed(
        &self,
        request: &EmbeddingsRequest,
        tags: &BTreeMap<String, String>,
    ) -> Result<EmbeddingsResponse, Error> {
        self.embed_inner(request, tags)
            .await
            .map_err(|e| self.scrub(e))
    }

    async fn embed_inner(
        &self,
        request: &EmbeddingsRequest,
        tags: &BTreeMap<String, String>,
    ) -> Result<EmbeddingsResponse, Error> {
        let target = self.target.translate(&request.model);
        let http = embeddings::build_request(&target, request)
            .map_err(|e| Error::from_translate(e, None))?;
        let tags = self.tags(tags)?;
        let resp = self.send(http, tags, Some(self.timeout), false).await?;
        let (status, retry_after, body) = read(resp, self.max_response_bytes).await?;
        check_redirect(status)?;
        embeddings::parse_response(&target, request, status, &body)
            .map_err(|e| Error::from_translate(e, retry_after))
    }
}
