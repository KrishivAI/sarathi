# Fuzz targets

One libFuzzer target for each group of readers in `sarathi-provider`. All of them take bytes that a client or a
provider controls. A target fails on a panic, on an input that takes over 10 seconds or 2 GB, and on the checks it
makes itself.

| Target | Reads | Also checks |
|---|---|---|
| `request` | a client's request, in each format | the request built for each provider is JSON |
| `answer` | a provider's whole answer | the answer written in each client format is JSON |
| `stream` | a provider's event stream | the same events however the stream is cut; what the client gets is JSON events |
| `native_stream` | a Messages stream, into one message | the same message however the stream is cut |
| `passthrough` | the usage in an answer passed on unchanged | the same usage however the answer is cut; the renamed model |
| `sse` | an event stream | the same events however the stream is cut |
| `media` | requests and answers for embeddings, images and audio | what is sent and written is JSON; an upload holds the file as it came; an unchanged transcript stays as it came |

The nightly workflow `fuzz.yml` runs each target for 10 minutes and keeps its corpus. To run one here:

```text
mkdir -p fuzz/corpus/stream
cargo +nightly fuzz run stream fuzz/corpus/stream fuzz/seeds/stream -- -max_total_time=60 -timeout=10
```

`seeds/` holds one input per case of the crate's test fixtures, with the target's leading bytes in front (each target's
first lines say what they are). When a run finds a failure, fix it, and add the input to `regressions/<target>/`: the
workflow replays those first.
