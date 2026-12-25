# Host seams: what a call is given

The traits a host implements to plug into the agent. The code and its doc comments are the reference for behaviour.
This note records why the signatures look as they do, so that they can gain information in later releases without
breaking the host's code again.

## One context value per seam
The calls below each take one context value that the crate builds. The context types are `#[non_exhaustive]`,
so a later release can add a field without changing a signature.

| Method | Context | Holds |
|---|---|---|
| `Tool::call`, `Toolbox::call` | `&CallContext` | the call id and its `StopSignal` |
| `ModelCaller::send` | `SendContext` | a `DeltaSink` for the pieces of a streamed answer |
| `PermissionHost::ask` | `&AskContext` | the call id, tool, input and subject |
| `GateHost::ask` | `&AskRequest` | the call id, tool, input and subject |

`ToolRunner::run` and `ToolRunner::execute` take the `&CallContext` in place of the bare call id, so a host that runs
tools itself keeps a clone of the signal and can interrupt the call. `CallContext::new` and `AskContext::new` are
public so that a host can test its own tools and answers, as is `AskRequest::new`.

`sarathi_core::Tools::run`, the core's own tool seam, is the exception: it takes the call id and the `StopSignal` as
arguments.

## Stopping
`StopSignal` fires once. A tool that writes should watch it and return soon with what it did; the core reads that
result for a short time after the interrupt. A read-only call is dropped without being polled again, so its cleanup
belongs in `Drop`. A toolbox or caller that wraps another one passes its context on.

## Streaming
`DeltaSink::push` takes the content block, its kind and the text, and hands them as a `Delta` to whatever made the sink. The driver reports each piece as
`Event::Delta`. The pieces are for display only: the returned answer is what the log stores. The driver holds at most
4,096 pieces that it has not reported and drops what is pushed beyond that, and it drops what is pushed after the call
returned or was cancelled. The built-in callers push nothing in 0.1.
