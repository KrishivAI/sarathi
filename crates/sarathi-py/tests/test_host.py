# SPDX-License-Identifier: Apache-2.0
"""A host extension with the module inside and a tool in Rust. Build it first: see `CLAUDE.md`, "Tests"."""

import importlib.util
import os
from importlib.machinery import ExtensionFileLoader

import pytest

import sarathi

PATH = os.environ.get("SARATHI_HOST")
pytestmark = pytest.mark.skipif(PATH is None, reason="SARATHI_HOST does not name the built example")


@pytest.fixture(scope="module")
def host():
    assert PATH is not None
    loader = ExtensionFileLoader("host", PATH)
    spec = importlib.util.spec_from_loader("host", loader)
    assert spec is not None
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


def finished(host, tools, *calls):
    replies = [{"type": "tool_use", "name": name, "input": arguments} for name, arguments in calls]
    agent = host.sarathi.Agent(model=host.sarathi.ScriptedModel([*replies, "ok"]), system="Test.", tools=tools)
    events = agent.session().run("go")
    return [(e["is_error"], e["preview"]) for e in events if e["type"] == "tool_finished"]


def test_what_python_sees_of_a_host_tool(host):
    tool = host.count()
    assert (tool.name, tool.description) == ("count", "Counts the characters of a text.")
    assert tool.schema["required"] == ["text"]
    assert repr(tool) == "<sarathi.HostTool count>"
    assert not callable(tool)
    with pytest.raises(TypeError):
        type(tool)()


def test_a_host_tool_next_to_a_function(host):
    @host.sarathi.tool(read_only=True)
    def double(n: int) -> int:
        """Double a number."""
        return 2 * n

    calls = [("count", {"text": "né"}), ("double", {"n": 4}), ("count", {})]
    assert finished(host, [host.count(), double], *calls) == [
        (False, "2"),
        (False, "8"),
        (True, "`text` is not a string"),
    ]


def test_one_host_tool_in_two_agents(host):
    tool = host.count()
    for text in ("a", "bc"):
        assert finished(host, [tool], ("count", {"text": text})) == [(False, str(len(text)))]


def test_a_function_with_the_name_of_a_host_tool(host):
    def count(text: str) -> int:
        """Count."""
        return len(text)

    with pytest.raises(ValueError, match="two tools are named `count`"):
        finished(host, [host.count(), count])


def test_objects_of_another_copy_of_the_module(host):
    model = sarathi.ScriptedModel(["ok"])
    with pytest.raises(TypeError, match="this tool belongs to another copy"):
        sarathi.Agent(model=model, system="Test.", tools=[host.count()])
    with pytest.raises(TypeError, match="this model belongs to another copy"):
        host.sarathi.Agent(model=model, system="Test.")
