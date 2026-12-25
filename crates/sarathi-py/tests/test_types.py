# SPDX-License-Identifier: Apache-2.0
"""Parameters and results that are more than plain JSON."""

import asyncio
import dataclasses
import datetime
import enum
import json
from typing import Annotated, Literal, NotRequired, Required, TypedDict

import pydantic
import pytest
from test_agent import agent, results, use
from test_async import events

import sarathi


class Color(enum.Enum):
    RED = "red"
    BLUE = "blue"


class Level(enum.IntEnum):
    LOW = 1
    HIGH = 2


class Range(TypedDict):
    start: Annotated[datetime.date, "First day."]
    end: NotRequired[datetime.date]


class Loose(TypedDict, total=False):
    key: Required[str]
    note: str


@dataclasses.dataclass
class Point:
    x: int
    y: int = 0

    def __post_init__(self):
        if self.x < 0:
            raise ValueError("x is negative")


@dataclasses.dataclass(frozen=True, kw_only=True)
class Shape:
    color: Color
    points: list[Point] = dataclasses.field(default_factory=list)


class Item(pydantic.BaseModel):
    name: str = pydantic.Field(description="Its name.", max_length=5)
    color: Color = Color.RED


class Tree(pydantic.BaseModel):
    value: int
    children: list["Tree"] = []


def schema_of(kind):
    def f(a: kind):
        """F."""

    return sarathi.tool(f).schema


def got(kind, *values):
    """What a tool with one parameter of type `kind` is called with for each value, or the error the model reads."""
    seen = []

    @sarathi.tool(read_only=True)
    def take(a: kind):
        """Take."""
        seen.append(a)

    out = []
    for value in values:
        [(is_error, text)] = results([use("take", a=value)], take)
        out.append(text if is_error else seen.pop())
        assert not seen
    return out


def test_schemas():
    a = schema_of(Color)["properties"]["a"]
    assert a == {"enum": ["red", "blue"]}
    a = schema_of(datetime.date | datetime.datetime)["properties"]["a"]
    assert a == {"anyOf": [{"type": "string", "format": "date"}, {"type": "string", "format": "date-time"}]}
    a = schema_of(Range)["properties"]["a"]
    assert a["required"] == ["start"]
    assert a["additionalProperties"] is False
    assert a["properties"]["start"] == {"type": "string", "format": "date", "description": "First day."}
    assert schema_of(Loose)["properties"]["a"]["required"] == ["key"]
    a = schema_of(Shape)["properties"]["a"]
    assert a["required"] == ["color"]
    assert a["properties"]["points"]["items"]["required"] == ["x"]


def test_model_schemas_share_the_root_definitions():
    schema = schema_of(list[Item] | Tree)
    text = json.dumps(schema["properties"])
    assert "$defs" not in text.replace("#/$defs/", "")
    refs = [part.split('"')[0] for part in json.dumps(schema).split("#/$defs/")[1:]]
    assert refs
    assert set(refs) == set(schema["$defs"])


def test_enums():
    assert got(Color, "red") == [Color.RED]
    [high, wrong] = got(Level, 2, 3)
    assert high is Level.HIGH
    assert "`a` must be" in wrong


def test_dates():
    day, moment = datetime.date(2026, 1, 31), datetime.datetime(2026, 1, 31, 9, 30, tzinfo=datetime.UTC)
    assert got(datetime.date, "2026-01-31") == [day]
    assert got(datetime.datetime, "2026-01-31T09:30:00Z") == [moment]
    # The first type of a union that can be made.
    assert got(datetime.date | datetime.datetime, "2026-01-31T09:30:00Z") == [moment]
    assert got(datetime.date | str | None, "2026-01-31", "soon", None) == [day, "soon", None]
    [wrong] = got(datetime.date, "2026-02-31")
    assert wrong.startswith("`a`: ")


def test_dicts_and_dataclasses():
    day = datetime.date(2026, 1, 31)
    assert got(Range, {"start": "2026-01-31"}) == [{"start": day}]
    assert got(dict[str, list[datetime.date]], {"k": ["2026-01-31"]}) == [{"k": [day]}]
    assert got(Shape, {"color": "blue", "points": [{"x": 1}]}) == [Shape(color=Color.BLUE, points=[Point(1, 0)])]
    assert got(
        Point,
        {},
        {"x": "1"},
        {"x": 1, "z": 2},
        {"x": -1},
    ) == ["`a.x` is missing", "`a.x` must be a whole number", "`a` has no field `z`", "`a`: x is negative"]
    assert got(list[Point], [{"x": 1}, {"x": -1}]) == ["`a[1]`: x is negative"]


@dataclasses.dataclass
class Leaves:
    how: str

    def __post_init__(self):
        raise SystemExit(self.how)


@pytest.mark.parametrize("on_loop", [False, True])
@pytest.mark.parametrize("is_async", [False, True])
def test_an_argument_that_cannot_be_made(is_async, on_loop):
    called = []

    def plain(a: Point | Leaves):
        """Take."""
        called.append(a)

    async def coroutine(a: Point | Leaves):
        """Take."""
        called.append(a)

    take = sarathi.tool(coroutine if is_async else plain, name="take", read_only=True)

    def run(value):
        session = agent([use("take", a=value), "ok"], take).session()

        async def main():
            turn = session.run_async("go")
            return turn, await asyncio.wait_for(events(turn), 20)

        if on_loop:
            turn, seen = asyncio.run(main())
        else:
            turn = session.run("go")
            seen = list(turn)
        return turn.outcome, [(e["is_error"], e["preview"]) for e in seen if e["type"] == "tool_finished"]

    # The model reads what is wrong and goes on.
    assert run({"x": -1}) == ("finished", [(True, "`a`: x is negative")])
    # An exit is not a wrong argument: it ends the turn, as from the function itself.
    outcome, _ = run({"how": "now"})
    assert outcome == "interrupted"
    assert called == []


def test_models():
    tree = {"value": 1, "children": [{"value": 2}]}
    assert got(Item, {"name": "bolt", "color": "blue"}) == [Item(name="bolt", color=Color.BLUE)]
    assert got(Tree, tree) == [Tree(value=1, children=[Tree(value=2)])]
    assert got(Item | None, None) == [None]
    [wrong] = got(Item, {"name": "too long"})
    assert wrong.startswith("`a`: ")
    assert "name" in wrong
    # A model takes the value as given; when it refuses it, the next type reads it its own way.
    [number] = got(Item | int, 2.0)
    assert (type(number), number) == (int, 2)


def test_results():
    @sarathi.tool(read_only=True)
    def give(kind: Literal["shape", "date", "enum", "model"]):
        """Give."""
        return {
            "shape": Shape(color=Color.RED, points=[Point(1, 2)]),
            "date": [datetime.date(2026, 1, 31)],
            "enum": Color.BLUE,
            "model": {"item": Item(name="bolt")},
        }[kind]

    kinds = ("shape", "date", "enum", "model")
    assert [(e, json.loads(t)) for e, t in results([use("give", kind=k) for k in kinds], give)] == [
        (False, {"color": "red", "points": [{"x": 1, "y": 2}]}),
        (False, ["2026-01-31"]),
        (False, "blue"),
        (False, {"item": {"name": "bolt", "color": "red"}}),
    ]


@dataclasses.dataclass
class Node:
    next: "Node | None" = None


@dataclasses.dataclass
class Odd:
    inner: set[int]


class Empty(enum.Enum):
    pass


class Pairs(enum.Enum):
    A = (1, 2)


def test_what_cannot_be_described_is_refused_by_name():
    for kind, says in [
        (Node, "parameter `a.next`: a type that contains itself"),
        (Odd, "parameter `a.inner`: the type set"),
        (Empty, "parameter `a`: the type"),
        (Pairs, "parameter `a`: the type"),
        (object, "parameter `a`: the type"),
    ]:
        with pytest.raises(sarathi.SchemaError) as error:
            schema_of(kind)
        assert says in str(error.value)
