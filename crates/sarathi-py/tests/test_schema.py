# SPDX-License-Identifier: Apache-2.0
"""What `tool` reads from a function."""

from typing import Annotated, Any, Literal, Optional

import pytest

import sarathi


def schema_of(function):
    return sarathi.tool(function).schema


def test_types_become_json_schema():
    @sarathi.tool
    def search(
        text: Annotated[str, "Words to look for."],
        limit: int = 10,
        score: float | None = None,
        tags: list[str] = [],  # noqa: B006
        weights: dict[str, float] = {},  # noqa: B006
        order: Literal["new", "old"] = "new",
        exact: Optional[bool] = None,  # noqa: UP045
    ) -> list[str]:
        """Search the
        catalog.

        Not for the model.
        """
        return []

    assert search.name == "search"
    assert search.description == "Search the catalog."
    schema = search.schema
    assert schema["type"] == "object"
    assert schema["required"] == ["text"]
    assert schema["additionalProperties"] is False
    properties = schema["properties"]
    assert set(properties) == {"text", "limit", "score", "tags", "weights", "order", "exact"}
    assert properties["text"] == {"type": "string", "description": "Words to look for."}
    assert properties["limit"]["type"] == "integer"
    assert properties["tags"] == {"type": "array", "items": {"type": "string"}}
    assert properties["weights"] == {"type": "object", "additionalProperties": {"type": "number"}}
    assert properties["order"]["enum"] == ["new", "old"]


def test_hints_written_as_text_are_read():
    def f(n: "int | None"):
        """F."""

    assert schema_of(f) == schema_of(with_plain_hint)


def with_plain_hint(n: int | None):
    """F."""


def test_no_parameters():
    def now():
        """The time."""

    assert schema_of(now)["properties"] == {}


def test_what_cannot_be_described_is_refused_by_name():
    def missing(a):
        """D."""

    def anything(a: Any):
        """D."""

    def bare(a: list):
        """D."""

    def keys(a: dict[int, str]):
        """D."""

    def nested(a: list[set[int]]):
        """D."""

    def star(*a: int):
        """D."""

    def stars(**a: int):
        """D."""

    def positional(a: int, /):
        """D."""

    for function in (missing, anything, bare, keys, nested, star, stars, positional):
        with pytest.raises(sarathi.SchemaError, match=f"tool `{function.__name__}`: parameter `a`"):
            sarathi.tool(function)


def test_a_tool_needs_a_description():
    def f():
        pass

    with pytest.raises(sarathi.SchemaError, match="docstring"):
        sarathi.tool(f)
    assert sarathi.tool(f, description="Does it.").description == "Does it."


def test_generators_are_refused():
    def g():
        """G."""
        yield 1

    async def h():
        """H."""
        yield 1

    for function in (g, h):
        with pytest.raises(sarathi.SchemaError, match="generator functions are not supported"):
            sarathi.tool(function)


def test_wrong_options():
    def f(a: int):
        """F."""

    with pytest.raises(ValueError, match="not both"):
        sarathi.tool(f, read_only=True, edits=True)
    with pytest.raises(sarathi.SchemaError, match="subject `b`"):
        sarathi.tool(f, subject="b")
    given = {"type": "object", "properties": {"a": {"type": "integer"}}}
    with pytest.raises(sarathi.SchemaError, match="subject `b`"):
        sarathi.tool(f, schema=given, subject="b")
    sarathi.tool(f, schema=given, subject="a")
    sarathi.tool(f, schema={"$ref": "#/$defs/a"}, subject="b")
    with pytest.raises(sarathi.SchemaError, match="name"):
        sarathi.tool(lambda: 1, description="L.")
    with pytest.raises(sarathi.SchemaError, match="must be a function"):
        sarathi.tool(3)  # ty: ignore[no-matching-overload]
    with pytest.raises(TypeError):
        sarathi.tool(f, readonly=True)  # ty: ignore[no-matching-overload]


def test_an_own_schema_and_name():
    own = {"type": "object", "properties": {"a": {"type": "string", "format": "date"}}, "required": ["a"]}

    @sarathi.tool(name="on_day", schema=own)
    def f(a):
        """F."""
        return a

    assert f.name == "on_day"
    assert f.schema == own


def test_a_tool_is_still_the_function():
    @sarathi.tool(read_only=True)
    def add(a: int, b: int = 1) -> int:
        """Add."""
        return a + b

    assert add(1) == 2
    assert add(1, b=4) == 5
    assert add.__wrapped__(2, 2) == 4
    assert repr(add) == "<sarathi.Tool add>"
