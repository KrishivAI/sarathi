# SPDX-License-Identifier: Apache-2.0
"""An agent whose tools are Python functions.

The names marked `type_check_only` are the shapes of the events. They are for type checkers and are not in the module:
import them under `if TYPE_CHECKING:`.
"""

from collections.abc import AsyncIterator, Awaitable, Callable, Iterator, Mapping, Sequence
from os import PathLike
from typing import Any, Literal, NotRequired, TypeAlias, TypedDict, final, overload, type_check_only

_Mode: TypeAlias = Literal["default", "accept_edits", "plan", "bypass"]
_Decision: TypeAlias = Literal["allow", "always", "deny"]
_Outcome: TypeAlias = Literal["finished", "ran_out", "interrupted", "refused", "failed", "unknown"]

class SarathiError(Exception):
    """The base of Sarathi's exceptions."""

class SessionBusy(SarathiError):
    """A turn of the session is still running."""

class SchemaError(SarathiError):
    """A function cannot be a tool as it is written."""

class ToolError(SarathiError):
    """Raise it in a tool: the model reads exactly its text."""

class TurnError(SarathiError):
    """`ask` got no finished turn; `outcome` says how it ended."""

    outcome: _Outcome

class Model:
    """A model: `Anthropic`, `OpenAI` or `ScriptedModel`."""

@final
class Anthropic(Model):
    """A Claude model. Without `api_key` the key is read from `ANTHROPIC_API_KEY`."""

    def __new__(
        cls, model: str, *, api_key: str | None = None, max_tokens: int = 8192, base_url: str | None = None
    ) -> Anthropic: ...

@final
class OpenAI(Model):
    """An OpenAI model. Without `api_key` the key is read from `OPENAI_API_KEY`."""

    def __new__(
        cls, model: str, *, api_key: str | None = None, max_tokens: int = 8192, base_url: str | None = None
    ) -> OpenAI: ...

@final
class ScriptedModel(Model):
    """A model that gives `replies` in order, for tests. Each is a string, a content block or a list of blocks."""

    def __new__(cls, replies: Sequence[str | Mapping[str, Any] | Sequence[Mapping[str, Any]]]) -> ScriptedModel: ...

@final
class Tool:
    """A function the model can call. Calling it calls the function."""

    def __call__(self, *args: Any, **kwargs: Any) -> Any: ...
    @property
    def name(self) -> str: ...
    @property
    def description(self) -> str: ...
    @property
    def schema(self) -> dict[str, Any]:
        """The JSON Schema of the arguments."""
    @property
    def __wrapped__(self) -> Callable[..., Any]: ...

@final
class HostTool:
    """A tool the host wrote in Rust. It goes in `tools=`; only the model calls it."""

    @property
    def name(self) -> str: ...
    @property
    def description(self) -> str: ...
    @property
    def schema(self) -> dict[str, Any]:
        """The JSON Schema of the arguments."""

@overload
def tool(
    function: Callable[..., Any],
    /,
    *,
    name: str | None = None,
    description: str | None = None,
    read_only: bool = False,
    edits: bool = False,
    evidence: str | None = None,
    subject: str | None = None,
    schema: Mapping[str, Any] | None = None,
) -> Tool:
    """Makes a function a tool: `@tool` or `@tool(read_only=True)`.

    The arguments' schema comes from the type hints and the description from the docstring's first paragraph. A tool
    that is not `read_only` changes things. In the mode `default` each of its calls needs the approval of the agent's
    `permissions` callback, and is refused without one; `accept_edits` allows the tools that `edits`, `plan` none of
    them and `bypass` all.
    """

@overload
def tool(
    function: None = None,
    /,
    *,
    name: str | None = None,
    description: str | None = None,
    read_only: bool = False,
    edits: bool = False,
    evidence: str | None = None,
    subject: str | None = None,
    schema: Mapping[str, Any] | None = None,
) -> Callable[[Callable[..., Any]], Tool]: ...
def cancelled() -> bool:
    """Whether the turn that called this tool was interrupted.

    A long tool that is not `async` asks now and then, and returns early. `False` outside a tool.
    """

@final
class Agent:
    """A model, a system prompt and tools: what sessions are started from."""

    def __new__(
        cls,
        *,
        model: Model,
        system: str,
        tools: Sequence[Tool | HostTool | Callable[..., Any]] = (),
        store: str | PathLike[str] | None = None,
        mode: _Mode = "default",
        max_steps: int | None = None,
        permissions: Callable[[str, Any], _Decision | Awaitable[_Decision]] | None = None,
    ) -> Agent: ...
    def session(self) -> Session:
        """Starts a new session."""
    def resume(self, session_id: str) -> Session:
        """Goes on with a stored session.

        The agent must have the system prompt, tools, model and `store` the session was started with. If `unfinished`
        is true, call `finish()` before the next turn.
        """

@final
class Session:
    """A conversation. One turn runs at a time."""

    @property
    def id(self) -> str: ...
    @property
    def unfinished(self) -> bool:
        """Whether a turn was cut short, by the end of the process that ran it, and `finish` has not taken it up."""
    def run(self, text: str) -> Turn:
        """Starts a turn and returns the iterator of its events. Closing or dropping it interrupts the turn."""
    def run_async(self, text: str) -> AsyncTurn:
        """Starts a turn and returns the async iterator of its events.

        `async` tools run on the caller's event loop. Closing or dropping the iterator interrupts the turn.
        """
    def finish(self) -> Turn:
        """Finishes the turn that was cut short and returns the iterator of its events, like `run`."""
    def finish_async(self) -> AsyncTurn:
        """Finishes the turn that was cut short and returns the async iterator of its events, like `run_async`."""
    def ask(self, text: str) -> str:
        """Runs a turn and returns its reply. Raises `TurnError` if the turn does not finish."""
    def steer(self, text: str) -> None:
        """Adds a message to the running turn."""
    def interrupt(self) -> None:
        """Asks the running turn to stop; it ends with the outcome `interrupted`. Does nothing when none is running."""

@final
class Turn(Iterator[Event]):
    """A running turn: an iterator of its events, each a `dict` with its name under `"type"`."""

    def __iter__(self) -> Turn: ...
    def __next__(self) -> Event: ...
    def close(self) -> None:
        """Interrupts the turn if it is running and drops its events. Does not wait."""
    @property
    def outcome(self) -> _Outcome | None:
        """How the turn ended, or `None` while it runs."""
    @property
    def reply(self) -> str | None:
        """The final text, or `None` while the turn runs or if it has none."""
    @property
    def unsent(self) -> list[dict[str, Any]]:
        """The `steer` messages the model did not see."""

@final
class AsyncTurn(AsyncIterator[Event]):
    """A running turn: an async iterator of its events, each a `dict` with its name under `"type"`."""

    def __aiter__(self) -> AsyncTurn: ...
    def __anext__(self) -> Awaitable[Event]: ...
    def close(self) -> None:
        """Interrupts the turn if it is running and drops its events. Does not wait."""
    def aclose(self) -> Awaitable[None]:
        """`close`, for `contextlib.aclosing`."""
    @property
    def outcome(self) -> _Outcome | None:
        """How the turn ended, or `None` while it runs."""
    @property
    def reply(self) -> str | None:
        """The final text, or `None` while the turn runs or if it has none."""
    @property
    def unsent(self) -> list[dict[str, Any]]:
        """The `steer` messages the model did not see."""

@type_check_only
class Usage(TypedDict):
    """Billed token counts of one call."""

    input_tokens: int
    output_tokens: int
    cache_creation_input_tokens: int
    cache_read_input_tokens: int

@type_check_only
class Range(TypedDict):
    """Bytes of the response body."""

    start: int
    end: int

@type_check_only
class PlainBlock(TypedDict):
    type: Literal["text", "thinking", "redacted_thinking", "server_tool_result", "compaction"]

@type_check_only
class ToolUseBlock(TypedDict):
    type: Literal["tool_use"]
    id: str
    name: str
    input: Range

@type_check_only
class ServerToolUseBlock(TypedDict):
    type: Literal["server_tool_use"]
    id: str
    name: str

@type_check_only
class OpaqueBlock(TypedDict):
    """A block type Sarathi does not know."""

    type: Literal["opaque"]
    block_type: str

@type_check_only
class Block(TypedDict):
    kind: PlainBlock | ToolUseBlock | ServerToolUseBlock | OpaqueBlock
    range: Range

@type_check_only
class ResponseView(TypedDict):
    """What Sarathi read from the model's response."""

    id: str | None
    model: str | None
    stop_reason: str | None
    stop_details: Any
    usage: Usage
    blocks: list[Block]

@type_check_only
class TurnStarted(TypedDict):
    type: Literal["turn_started"]
    turn: int

@type_check_only
class ModelCall(TypedDict):
    type: Literal["model_call"]
    seq: int
    provider: str
    model: str

@type_check_only
class Delta(TypedDict):
    """A piece of the reply as it streams in."""

    type: Literal["delta"]
    block: int
    kind: Literal["text", "thinking", "input_json", "unknown"]
    text: str

@type_check_only
class AssistantMessage(TypedDict):
    type: Literal["assistant_message"]
    seq: int
    view: ResponseView

@type_check_only
class PermissionAsked(TypedDict):
    type: Literal["permission_asked"]
    call: str
    tool: str
    input: Any
    # What the call acts on; there only when the tool names one (`subject=`).
    subject: NotRequired[str]

@type_check_only
class ToolStarted(TypedDict):
    type: Literal["tool_started"]
    call: str
    tool: str

@type_check_only
class ToolFinished(TypedDict):
    type: Literal["tool_finished"]
    call: str
    is_error: bool
    preview: str

@type_check_only
class SegmentStarted(TypedDict):
    type: Literal["segment_started"]
    segment: int
    reason: Literal["compaction", "protocol_switch", "fork", "unknown"]

@type_check_only
class UsageReported(TypedDict):
    type: Literal["usage"]
    seq: int
    usage: Usage
    cost_micros: int | None

@type_check_only
class ErrorReported(TypedDict):
    type: Literal["error"]
    kind: Literal[
        "auth",
        "permission",
        "not_found",
        "invalid_request",
        "context_overflow",
        "rate_limited",
        "upstream",
        "network",
        "timeout",
        "malformed",
        "history_mismatch",
        "refusal",
        "unassemblable",
        "circuit_open",
        "budget_exceeded",
        "tool",
        "permission_denied",
        "guard",
        "log",
        "cancelled",
        "internal",
        "unknown",
    ]
    detail: str

@type_check_only
class Done(TypedDict):
    type: Literal["done"]
    turn: int
    outcome: _Outcome

# A later version can add events: skip the ones you do not know.
Event: TypeAlias = (
    TurnStarted
    | ModelCall
    | Delta
    | AssistantMessage
    | PermissionAsked
    | ToolStarted
    | ToolFinished
    | SegmentStarted
    | UsageReported
    | ErrorReported
    | Done
)
