# SPDX-License-Identifier: Apache-2.0
"""The turns every binding must answer with the same events: `sarathi-binding/tests/parity.json`."""

import json
from pathlib import Path

import pytest

import sarathi

PARITY = json.loads((Path(__file__).parents[2] / "sarathi-binding/tests/parity.json").read_text("utf-8"))


@sarathi.tool(read_only=True)
def add(a: int, b: int) -> int:
    """Add."""
    return a + b


class Error(Exception):
    """Named as in JavaScript: the class is part of what the model reads."""


@sarathi.tool(read_only=True)
def fail() -> str:
    """Fail."""
    raise Error("broken")


@sarathi.tool(read_only=True)
def record() -> dict:
    """Record."""
    return {"text": "ü", "none": None}


@sarathi.tool
def write() -> str:
    """Write."""
    return "written"


def same(value):
    """The value without the fields that differ by run. A tool's input is the script's own: nothing in it differs."""
    if isinstance(value, dict):
        kept = {name: field for name, field in value.items() if name not in PARITY["differ"]}
        return {name: field if name == "input" else same(field) for name, field in kept.items()}
    if isinstance(value, str) and value.startswith("{"):
        return json.loads(value)  # The languages differ in the spaces.
    return [same(item) for item in value] if isinstance(value, list) else value


def test_there_are_scripts():
    assert PARITY["scripts"]


@pytest.mark.parametrize("script", PARITY["scripts"], ids=lambda script: script["name"])
def test_parity(script):
    assert set(script) <= {"name", "mode", "max_steps", "permission", "replies", "turns"}
    assert script["turns"]
    answer = script.get("permission")
    agent = sarathi.Agent(
        model=sarathi.ScriptedModel(script["replies"]),
        system="Test.",
        tools=[add, fail, record, write],
        mode=script["mode"],
        max_steps=script.get("max_steps"),
        permissions=(lambda *_: answer) if answer else None,
    )
    session = agent.session()
    for expected in script["turns"]:
        turn = session.run(expected["prompt"])
        events = [same(event) for event in turn]
        assert {"prompt": expected["prompt"], "reply": turn.reply, "events": events} == expected
