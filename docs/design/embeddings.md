# Embeddings (`sarathi-provider`)

`Client::embed` sends texts to one model and returns one vector per text. It uses OpenAI's
`/embeddings` format, for a gateway, OpenAI and OpenAI-compatible servers. With the `server` feature
it also asks Azure OpenAI (the same format at the deployment's address) and Gemini
(`batchEmbedContents`).

| Subject | Rule |
|---|---|
| Support | `Capabilities::embeddings`, from `ProviderKind::supports_embeddings`; false for Anthropic and the Responses API, which have none, and for Azure and Gemini without the `server` feature. A call to them fails before anything is sent |
| Order | vectors are in input order, by the `index` of each row, or by position when a row has none |
| Refused answers | a count other than the number of texts, an index used twice or out of range, an empty vector, vectors of different lengths, a number that is not finite: all `Malformed` |
| Limits | the client's timeout and response size limit, as for chat |
| Usage | `prompt_tokens` is `None` when the server does not report it, never 0 |
| Tags | sent to a gateway only |
| Retries | none here; `Error::retryable` and `Error::retry_after` tell the caller |

`types::EmbeddingsRequest` (the provider-neutral request) and `EmbeddingsResponse` are `#[non_exhaustive]`, so a field
can be added later (see `provider-api.md`). Not done: base64 vectors from a provider, token-array input and splitting a
large batch.

## The caller's side (`server`)

A gateway reads a client's request with `wire::embeddings::parse_request` (`wire` is outside the version promise). The
`ParsedRequest` holds the wire request, the encoding the client asked for and the names of the fields that are not
carried over (`dropped`). `parse_response_from` reads the answer of any provider kind, and `write_response` writes it
back in OpenAI's format, as numbers or base64.
