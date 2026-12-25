# Embeddings (`sarathi-provider`)

`Client::embed` sends texts to one model and returns one vector per text. It uses OpenAI's
`/embeddings` format, for a gateway, OpenAI and OpenAI-compatible servers.

| Subject | Rule |
|---|---|
| Support | `Capabilities::embeddings`, from `ProviderKind::supports_embeddings`; false for Anthropic, which has no embeddings API. A call to it fails before anything is sent |
| Order | vectors are in input order, by the `index` of each row, or by position when a row has none |
| Refused answers | a count other than the number of texts, an index used twice or out of range, an empty vector, vectors of different lengths, a number that is not finite: all `Malformed` |
| Limits | the client's timeout and response size limit, as for chat |
| Usage | `prompt_tokens` is `None` when the server does not report it, never 0 |
| Tags | sent to a gateway only |
| Retries | none here; `Error::retryable` and `Error::retry_after` tell the caller |

`types::EmbeddingsRequest` (the provider-neutral request) and `EmbeddingsResponse` are `#[non_exhaustive]`, so a field can be added later
(see `provider-api.md`). Not done: base64 vectors, token-array input, splitting a large batch, and embeddings in other formats.
