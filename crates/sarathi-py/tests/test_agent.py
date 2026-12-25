# SPDX-License-Identifier: Apache-2.0
"""Turns with a scripted model."""

import _thread
import contextvars
import gc
import json
import logging
import multiprocessing
import os
import subprocess
import sys
import threading
import time
import weakref

import pytest

import sarathi


def use(name, **arguments):
    return {"type": "tool_use", "name": name, "input": arguments}


def agent(replies, *tools, **options):
    options.setdefault("mode", "bypass")
    return sarathi.Agent(model=sarathi.ScriptedModel(replies), system="Test.", tools=list(tools), **options)


def results(replies, *tools, **options):
    """What the model reads for each call: whether it is an error, and the text."""
    events = agent([*replies, "ok"], *tools, **options).session().run("go")
    return [(e["is_error"], e["preview"]) for e in events if e["type"] == "tool_finished"]


@sarathi.tool(read_only=True)
def add(a: int, b: int) -> int:
    """Add two numbers."""
    return a + b


def test_a_turn_with_a_tool():
    turn = agent([use("add", a=2, b=3), "It is 5."], add).session().run("2 + 3?")
    assert iter(turn) is turn
    assert turn.outcome is None or turn.outcome == "finished"
    events = list(turn)
    names = [e["type"] for e in events]
    assert names[-1] == "done"
    assert "tool_started" in names and "tool_finished" in names
    assert turn.outcome == "finished"
    assert turn.reply == "It is 5."
    assert turn.unsent == []
    assert list(turn) == []


def test_ask():
    session = agent(["One.", "Two."]).session()
    assert session.ask("1") == "One."
    assert session.ask("2") == "Two."
    assert session.id in repr(session)


def test_ask_raises_when_the_turn_does_not_finish():
    session = agent([]).session()
    with pytest.raises(sarathi.TurnError) as raised:
        session.ask("hello")
    assert raised.value.outcome == "failed"
    assert isinstance(raised.value, sarathi.SarathiError)


def test_plain_functions_are_tools():
    seen = []

    def note(text: str):
        """Note it."""
        seen.append(text)

    assert agent([use("note", text="ü"), "ok"], note).session().ask("go") == "ok"
    assert seen == ["ü"]


def test_what_the_tool_gets_is_checked_first():
    calls = []

    @sarathi.tool(read_only=True)
    def half(n: int) -> int:
        """Half."""
        calls.append(n)
        return n // 2

    wrong, right = results([use("half", n="four"), use("half", n=4)], half)
    assert wrong[0] and "n" in wrong[1]
    assert right == (False, "2")
    assert calls == [4]


def test_a_whole_float_is_an_integer_for_the_tool():
    seen = []

    @sarathi.tool(read_only=True)
    def show(n: int):
        """Show."""
        seen.append(n)

    [(is_error, _)] = results([use("show", n=2.0)], show)
    assert not is_error
    assert [(type(n), n) for n in seen] == [(int, 2)]


def test_a_tool_needs_approval_unless_it_only_reads():
    calls = []

    @sarathi.tool
    def drop(table: str):
        """Drop a table."""
        calls.append(table)

    [(is_error, _)] = results([use("drop", table="t")], drop, mode="default")
    assert is_error
    assert calls == []


def test_exceptions_are_results(caplog):
    @sarathi.tool(read_only=True)
    def fail(how: str) -> str:
        """Fail."""
        if how == "told":
            raise sarathi.ToolError("no such table")
        raise KeyError("x" * 5000)

    with caplog.at_level(logging.ERROR, logger="sarathi"):
        assert results([use("fail", how="told")], fail) == [(True, "no such table")]
    assert caplog.records == []
    with caplog.at_level(logging.ERROR, logger="sarathi"):
        [(is_error, text)] = results([use("fail", how="other")], fail)
    assert is_error
    assert text.startswith("KeyError: 'xxx")
    [record] = caplog.records
    assert "fail" in record.getMessage()
    assert record.exc_info[0] is KeyError


def test_a_result_that_is_not_json_is_an_error():
    @sarathi.tool(read_only=True)
    def odd(kind: str):
        """Odd."""
        return {"nan": float("nan"), "object": object()}[kind]

    for kind in ("nan", "object"):
        [(is_error, text)] = results([use("odd", kind=kind)], odd)
        assert is_error
        assert text.startswith("the tool's result is not JSON"), text


def test_results_are_text_or_json():
    @sarathi.tool(read_only=True)
    def give(kind: str):
        """Give."""
        return {"text": "plain", "none": None, "object": {"a": [1, "é"]}}[kind]

    replies = [use("give", kind=k) for k in ("text", "none", "object")]
    assert results(replies, give) == [(False, "plain"), (False, "null"), (False, '{"a": [1, "é"]}')]


def test_a_lone_surrogate_in_a_result_is_replaced():
    @sarathi.tool(read_only=True)
    def files(nested: bool):
        """Files."""
        return ["a\udcff.txt"] if nested else "a\udcff.txt"

    for nested in (False, True):
        [(is_error, text)] = results([use("files", nested=nested)], files)
        assert not is_error
        assert "a\ufffd" in text


def test_context_variables_reach_the_tool():
    user = contextvars.ContextVar("user", default="nobody")
    seen = []

    @sarathi.tool(read_only=True)
    def who():
        """Who."""
        seen.append(user.get())
        user.set("changed")

    session = agent([use("who"), use("who"), "ok"], who).session()
    user.set("ada")
    session.ask("go")
    assert seen == ["ada", "ada"]
    assert user.get() == "ada"


def test_a_refused_run_leaves_the_running_turn_its_context():
    user = contextvars.ContextVar("user", default="nobody")
    inside, leave = threading.Event(), threading.Event()
    seen = []

    @sarathi.tool(read_only=True)
    def who():
        """Who."""
        seen.append(user.get())
        inside.set()
        assert leave.wait(20)

    session = agent([use("who"), use("who"), "ok"], who).session()
    user.set("ada")
    turn = session.run("go")
    assert inside.wait(20)
    user.set("bob")
    with pytest.raises(sarathi.SessionBusy):
        session.run("again")
    leave.set()
    list(turn)
    assert seen == ["ada", "ada"]


def test_one_turn_at_a_time_and_steer():
    inside, leave = threading.Event(), threading.Event()

    @sarathi.tool(read_only=True)
    def wait():
        """Wait."""
        inside.set()
        assert leave.wait(20)

    session = agent([use("wait"), "ok"], wait).session()
    with pytest.raises(sarathi.SarathiError, match="no turn"):
        session.steer("early")
    turn = session.run("go")
    assert inside.wait(20)
    with pytest.raises(sarathi.SessionBusy):
        session.run("again")
    session.steer("also this")
    leave.set()
    list(turn)
    assert turn.outcome == "finished"


def test_steering_an_abandoned_turn_is_an_error():
    session = agent(["one", "two"]).session()
    for _ in session.run("go"):
        break
    with pytest.raises(sarathi.SarathiError):
        session.steer("lost")
    assert session.ask("again") in {"one", "two"}


def test_a_tool_cannot_run_its_own_session():
    raised = []

    @sarathi.tool(read_only=True)
    def again():
        """Again."""
        try:
            session.run("inner")
        except sarathi.SessionBusy as error:
            raised.append(error)

    session = agent([use("again"), "ok"], again).session()
    assert session.ask("go") == "ok"
    assert len(raised) == 1


def blocked():
    """A tool that waits, the event that says it runs and the event that ends it."""
    inside, leave = threading.Event(), threading.Event()

    @sarathi.tool(read_only=True)
    def wait():
        """Wait."""
        inside.set()
        leave.wait(20)

    return wait, inside, leave


def test_interrupt():
    wait, inside, leave = blocked()
    session = agent([use("wait"), "one", "two"], wait).session()
    turn = session.run("go")
    assert inside.wait(20)
    session.interrupt()
    leave.set()
    list(turn)
    assert turn.outcome == "interrupted"
    assert session.ask("next") in ("one", "two")


@pytest.mark.parametrize("how", ["close", "drop"])
def test_leaving_a_turn_interrupts_it(how):
    wait, inside, leave = blocked()
    session = agent([use("wait"), "one", "two"], wait).session()
    turn = session.run("go")
    assert inside.wait(20)
    if how == "close":
        turn.close()
        assert list(turn) == []
    del turn
    leave.set()
    deadline = time.monotonic() + 20
    while True:
        try:
            assert session.ask("next") in ("one", "two")
            break
        except sarathi.SessionBusy:
            assert time.monotonic() < deadline
            time.sleep(0.01)


def test_ctrl_c_ends_the_turn_and_is_raised():
    wait, inside, leave = blocked()
    session = agent([use("wait"), "one", "two"], wait).session()

    def press():
        inside.wait(20)
        _thread.interrupt_main()
        leave.set()

    threading.Thread(target=press).start()
    with pytest.raises(KeyboardInterrupt):
        session.ask("go")
    assert session.ask("next") in ("one", "two")


def test_the_session_lives_as_long_as_its_turn_and_no_longer():
    class Owner:
        def look(self) -> str:
            """Look."""
            return "seen"

    owner = Owner()
    gone = weakref.ref(owner)
    turn = agent([use("look"), "ok"], owner.look).session().run("go")
    del owner
    gc.collect()
    list(turn)
    assert turn.outcome == "finished"
    del turn
    wait_until_gone(gone)


def test_a_context_that_holds_the_session_does_not_keep_it():
    class Owner:
        def look(self) -> str:
            """Look."""
            return "seen"

    def use_it():
        owner = Owner()
        session = agent([use("look"), "ok"], owner.look).session()
        contextvars.ContextVar("session").set(session)
        assert session.ask("go") == "ok"
        return weakref.ref(owner)

    # In a context of its own, so that the variable goes with it.
    wait_until_gone(contextvars.copy_context().run(use_it))


def wait_until_gone(gone):
    deadline = time.monotonic() + 20
    while gone() is not None:
        assert time.monotonic() < deadline
        gc.collect()
        time.sleep(0.01)


def test_the_log_is_written(tmp_path):
    session = agent(["ok"], store=tmp_path).session()
    session.ask("go")
    files = [p for p in tmp_path.rglob("*") if p.is_file()]
    assert files
    for line in files[0].read_text().splitlines():
        json.loads(line)


def resumed(session_id, replies, *tools, **options):
    """The session, once the log's last owner has let go of it."""
    for _ in range(200):
        try:
            return agent(replies, *tools, **options).resume(session_id)
        except sarathi.SarathiError as error:
            last = error
            time.sleep(0.02)
    raise last


def test_a_stored_session_goes_on(tmp_path):
    session = agent(["one"], store=tmp_path).session()
    assert session.ask("go") == "one"
    name = session.id
    del session
    gc.collect()
    session = resumed(name, ["two"], store=tmp_path)
    assert session.id == name
    assert session.unfinished is False
    with pytest.raises(sarathi.SarathiError, match="no unfinished turn"):
        session.finish()
    assert session.ask("again") == "two"


CUT_SHORT = """
import os, sys, sarathi

@sarathi.tool(read_only=True)
def die() -> str:
    'Ends the process.'
    os._exit(7)

replies = [{"type": "tool_use", "name": "die", "input": {}}]
model = sarathi.ScriptedModel(replies)
session = sarathi.Agent(model=model, system="Test.", tools=[die], store=sys.argv[1], mode="bypass").session()
print(session.id, flush=True)
session.ask("go")
"""


def test_a_turn_cut_short_by_the_end_of_the_process(tmp_path):
    @sarathi.tool(read_only=True)
    def die() -> str:
        """Ends the process."""
        return "alive"

    command = [sys.executable, "-c", CUT_SHORT, tmp_path]
    done = subprocess.run(command, check=False, capture_output=True, text=True, timeout=60)
    assert done.returncode == 7, done.stderr
    session = resumed(done.stdout.strip(), ["done now", "next"], die, store=tmp_path)
    assert session.unfinished is True
    with pytest.raises(sarathi.SarathiError, match="finish it first"):
        session.run("too soon")
    turn = session.finish()
    assert [e["type"] for e in turn][-1] == "done"
    assert turn.reply == "done now"
    assert session.unfinished is False
    assert session.ask("again") == "next"


def test_an_open_session_cannot_be_resumed(tmp_path):
    session = agent(["one"], store=tmp_path).session()
    name = session.id
    with pytest.raises(sarathi.SarathiError, match="locked by another writer"):
        agent([], store=tmp_path).resume(name)
    assert session.ask("go") == "one"
    del session
    gc.collect()
    assert resumed(name, ["two"], store=tmp_path).ask("go") == "two"


def test_wrong_resumes(tmp_path):
    with pytest.raises(ValueError):
        agent([], store=tmp_path).resume("no id")
    session = agent([]).session()
    with pytest.raises(sarathi.SarathiError, match="store"):
        agent([]).resume(session.id)
    with pytest.raises(sarathi.SarathiError):
        agent([], store=tmp_path).resume(session.id)


def test_wrong_agents():
    with pytest.raises(ValueError, match="two tools are named `add`"):
        agent([], add, add)
    with pytest.raises(ValueError, match="'yolo'|\"yolo\""):
        agent([], mode="yolo")
    with pytest.raises(TypeError):
        sarathi.Agent(model="claude", system="")  # ty: ignore[invalid-argument-type]


def test_keys(monkeypatch):
    monkeypatch.delenv("ANTHROPIC_API_KEY", raising=False)
    monkeypatch.setenv("OPENAI_API_KEY", "sk-from-env")
    with pytest.raises(ValueError, match="ANTHROPIC_API_KEY"):
        sarathi.Anthropic("some-model")
    assert "sk-" not in repr(sarathi.OpenAI("some-model"))
    given = sarathi.Anthropic("some-model", api_key="sk-given")
    assert isinstance(given, sarathi.Model)
    assert repr(given) == 'Anthropic("some-model")'


@pytest.mark.skipif(not hasattr(os, "fork"), reason="no fork")
@pytest.mark.filterwarnings("ignore::DeprecationWarning")
def test_a_forked_child_gets_an_error_not_a_hang():
    agent(["ok"]).session().ask("start the runtime")

    def child(pipe):
        try:
            agent(["ok"]).session()
        except sarathi.SarathiError as error:
            pipe.send(str(error))

    here, there = multiprocessing.Pipe()
    process = multiprocessing.get_context("fork").Process(target=child, args=(there,))
    process.start()
    assert here.poll(20)
    assert "fork" in here.recv()
    process.join(20)


def test_python_can_exit_during_a_turn():
    code = """
import sarathi, threading, time
inside = threading.Event()
@sarathi.tool(read_only=True)
def wait():
    "Wait."
    inside.set()
    time.sleep(1)
model = sarathi.ScriptedModel([{"type": "tool_use", "name": "wait", "input": {}}, "ok"])
turn = sarathi.Agent(model=model, system="", tools=[wait]).session().run("go")
assert inside.wait(20)
"""
    done = subprocess.run([sys.executable, "-c", code], check=False, capture_output=True, text=True, timeout=30)
    assert (done.returncode, done.stderr) == (0, "")
