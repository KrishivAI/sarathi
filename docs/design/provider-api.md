# Provider API

The public types of `sarathi-provider` that callers build or read, and the choices behind them. The code is the
reference for field details (`crates/sarathi-provider/src/wire/types.rs`, `src/wire/provider/mod.rs` and
`src/http/target.rs`).

## Adding fields without breaking callers
Providers and wire formats gain fields between releases, so these types are `#[non_exhaustive]`. Other crates cannot
write them as struct literals; they use a constructor and then set fields.

| Type | Built with |
|---|---|
| `types::ChatRequest` | `ChatRequest::new(model, messages)` |
| `types::ChatResponse` | `ChatResponse::new(model, message)` |
| `types::EmbeddingsRequest` | `EmbeddingsRequest::new(model, input)` |
| `EmbeddingsResponse` | read only |
| `types::Usage` | `Usage::default()` |
| `ImageRequest` (`server`) | `ImageRequest::new(model, prompt)` |
| `TranscribeRequest`, `AudioFile` (`server`) | `TranscribeRequest::new(task, model, file)`, `AudioFile::new(name, content_type, bytes)` |
| `SpeechRequest` (`server`) | `SpeechRequest::new(model, input, voice)` |
| `ImageResponse`, `Image`, `ImageUsage`, `TranscriptAnswer`, `AudioUsage`, `Speech` (`server`) | read only |
| `wire::embeddings::ParsedRequest` (`server`, hidden) | `wire::embeddings::parse_request(body)` |
| `wire::provider::Target` (hidden, outside the version promise) | `Target::new(kind, base_url, api_key, model)` |
| `http::Target::Provider` | `Target::provider(kind, base_url, key)` or a named constructor |
| `http::Capabilities` | read only |

A new field needs a default that means "not set", so a request built by older code keeps its meaning.

## Usage counts
Each count of `Usage` is an `Option<u32>`. `None` means that the provider did not report the count; `Some(0)` means
that it reported zero. A caller that bills or limits by usage must be able to tell the two apart.

- `input_tokens` leaves out tokens read from or written to a cache, when the provider reports those counts. A provider
  that does not report them has them in `input_tokens`.
- `reasoning_tokens` is a part of `output_tokens` and is never added to it.
- `input_volume()` is `None` if `input_tokens` was not reported. A cache count that was not reported adds nothing.
- `total_volume()` is `None` if the input volume or `output_tokens` was not reported.

## Tags header
Tags go to a gateway in the `x-krishiv-tags` header, as compact JSON in ASCII of at most 1 KiB. They are never sent to
a provider. Before 0.1 the header was named `x-uf-tags`; that name is no longer sent, and a gateway that reads only the
old name ignores the tags.
