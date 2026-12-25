# SPDX-License-Identifier: Apache-2.0
"""Async turns, async tools, cancellation and the permission callback."""

import asyncio
import contextlib
import contextvars
import subprocess
import sys
import threading
import time

import pytest
from test_agent import add, agent, blocked, results, use

import sarathi

WAIT = 20


async def events(turn):
    return [event async for event in turn]


async def until(done):
    async with asyncio.timeout(WAIT):
        while not done():
            await asyncio.sleep(0.005)


async def ask(session, text="next"):
    """Runs a turn once the one that was left has ended."""
    async with asyncio.timeout(WAIT):
        while True:
            try:
                turn = session.run_async(text)
                break
            except sarathi.SessionBusy:
                await asyncio.sleep(0.005)
        await events(turn)
    return turn


def waiting(read_only=True):
    """An async tool that waits for ever, and what happened to it."""
    seen = []

    async def wait():
        """Wait."""
        seen.append("started")
        try:
            await asyncio.sleep(3600)
        except asyncio.CancelledError:
            seen.append("cancelled")
            raise

    return sarathi.tool(wait, read_only=read_only), seen


def test_an_async_turn():
    async def main():
        turn = agent([use("add", a=2, b=3), "It is 5."], add).session().run_async("2 + 3?")
        assert aiter(turn) is turn
        seen = await events(turn)
        assert seen[-1]["type"] == "done"
        assert "tool_finished" in [e["type"] for e in seen]
        assert (turn.outcome, turn.reply, turn.unsent) == ("finished", "It is 5.", [])
        assert await events(turn) == []

    asyncio.run(main())


def test_an_async_turn_needs_a_loop():
    session = agent(["ok"]).session()
    with pytest.raises(RuntimeError, match="running event loop"):
        session.run_async("go")
    assert session.ask("go") == "ok"


def test_the_loop_goes_on_while_a_turn_waits():
    wait, inside, leave = blocked()

    async def main():
        reader = asyncio.create_task(events(agent([use("wait"), "ok"], wait).session().run_async("go")))
        await until(inside.is_set)
        leave.set()
        assert (await reader)[-1]["type"] == "done"

    asyncio.run(main())


def test_an_async_tool_under_run():
    @sarathi.tool(read_only=True)
    async def double(n: int) -> int:
        """Double."""
        await asyncio.sleep(0)
        return 2 * n

    @sarathi.tool(read_only=True)
    async def fail():
        """Fail."""
        await asyncio.sleep(0)
        raise ValueError("no such table")

    good, bad = results([use("double", n=4), use("fail")], double, fail)
    assert good == (False, "8")
    assert bad[0] and "no such table" in bad[1]


def test_an_async_tool_runs_on_the_callers_loop():
    user = contextvars.ContextVar("user", default="nobody")
    seen = []

    @sarathi.tool(read_only=True)
    async def who():
        """Who."""
        seen.append((asyncio.get_running_loop(), user.get()))
        user.set("changed")

    async def main():
        user.set("ada")
        await events(agent([use("who"), use("who"), "ok"], who).session().run_async("go"))
        assert seen == [(asyncio.get_running_loop(), "ada")] * 2
        assert user.get() == "ada"

    asyncio.run(main())


@pytest.mark.parametrize("read_only", [True, False])
def test_an_interrupt_cancels_an_async_tool(read_only):
    wait, seen = waiting(read_only)

    async def main():
        session = agent([use("wait"), "one", "two"], wait).session()
        turn = session.run_async("go")
        reader = asyncio.create_task(events(turn))
        await until(lambda: seen)
        session.interrupt()
        async with asyncio.timeout(WAIT):
            await reader
        assert turn.outcome == "interrupted"
        await until(lambda: len(seen) == 2)

    asyncio.run(main())
    assert seen == ["started", "cancelled"]


@pytest.mark.parametrize("read_only", [True, False])
def test_an_interrupt_cancels_an_async_tool_under_run(read_only):
    wait, seen = waiting(read_only)
    session = agent([use("wait"), "one", "two"], wait).session()
    turn = session.run("go")
    deadline = time.monotonic() + WAIT
    while not seen:
        assert time.monotonic() < deadline
        time.sleep(0.005)
    session.interrupt()
    list(turn)
    assert turn.outcome == "interrupted"
    while len(seen) < 2:
        assert time.monotonic() < deadline
        time.sleep(0.005)
    assert seen == ["started", "cancelled"]


def test_a_tool_that_cancels_itself_is_an_error():
    @sarathi.tool(read_only=True)
    async def quit_early():
        """Quit."""
        raise asyncio.CancelledError

    [(is_error, text)] = results([use("quit_early")], quit_early)
    assert is_error and "cancelled" in text


def test_a_plain_tool_can_ask_whether_it_is_cancelled():
    inside, seen = threading.Event(), []

    @sarathi.tool
    def work():
        """Work."""
        seen.append(sarathi.cancelled())
        inside.set()
        deadline = time.monotonic() + WAIT
        while not sarathi.cancelled() and time.monotonic() < deadline:
            time.sleep(0.005)
        seen.append(sarathi.cancelled())

    assert sarathi.cancelled() is False
    session = agent([use("work"), "one"], work).session()
    turn = session.run("go")
    assert inside.wait(WAIT)
    session.interrupt()
    list(turn)
    assert turn.outcome == "interrupted"
    assert seen == [False, True]
    assert sarathi.cancelled() is False


@pytest.mark.parametrize("how", ["aclose", "aclosing", "drop", "cancel"])
def test_leaving_an_async_turn_interrupts_it(how):
    wait, seen = waiting()

    async def main():
        session = agent([use("wait"), "one", "two"], wait).session()
        turn = session.run_async("go")
        if how == "cancel":
            reader = asyncio.create_task(events(turn))
            del turn
            await until(lambda: seen)
            reader.cancel()
            with pytest.raises(asyncio.CancelledError):
                await reader
            del reader
        elif how == "aclosing":
            async with contextlib.aclosing(turn):
                await until(lambda: seen)
        else:
            await until(lambda: seen)
            if how == "aclose":
                await turn.aclose()
                assert await events(turn) == []
        turn = None
        assert (await ask(session)).reply in ("one", "two")
        await until(lambda: len(seen) == 2)

    asyncio.run(main())


def test_a_timeout_loses_no_event():
    wait, inside, leave = blocked()

    async def main():
        turn = agent([use("wait"), "ok"], wait).session().run_async("go")
        seen, timeouts = [], 0
        while True:
            try:
                seen.append(await asyncio.wait_for(anext(turn), 0.05))
            except TimeoutError:
                timeouts += 1
                assert inside.is_set() or timeouts < 200
                if inside.is_set():
                    leave.set()
            except StopAsyncIteration:
                break
        names = [e["type"] for e in seen]
        assert timeouts > 0
        assert names.count("tool_started") == names.count("tool_finished") == 1
        assert names[-1] == "done"

    asyncio.run(main())


def test_an_event_that_came_as_the_wait_was_cancelled_is_kept():
    async def main():
        for _ in range(50):
            turn = agent([use("add", a=1, b=1), "ok"], add).session().run_async("go")
            names = []
            while True:
                step = asyncio.ensure_future(anext(turn))
                await asyncio.sleep(0)
                step.cancel()
                try:
                    names.append((await step)["type"])
                except asyncio.CancelledError:
                    continue
                except StopAsyncIteration:
                    break
            assert names.count("tool_started") == names.count("tool_finished") == 1
            assert names[-1] == "done"

    asyncio.run(main())


def test_one_task_waits_at_a_time():
    wait, inside, leave = blocked()

    async def main():
        turn = agent([use("wait"), "ok"], wait).session().run_async("go")
        reader = asyncio.create_task(events(turn))
        await until(inside.is_set)
        await asyncio.sleep(0.05)
        with pytest.raises(RuntimeError):
            await anext(turn)
        leave.set()
        assert (await reader)[-1]["type"] == "done"

    asyncio.run(main())


def test_a_refused_run_leaves_the_running_turn_its_context():
    user = contextvars.ContextVar("user", default="nobody")
    wait, inside, leave = blocked()
    seen = []

    @sarathi.tool(read_only=True)
    def who():
        """Who."""
        seen.append(user.get())

    session = agent([use("wait"), use("who"), "ok"], wait, who).session()
    user.set("ada")
    turn = session.run("go")
    assert inside.wait(WAIT)
    user.set("grace")
    with pytest.raises(sarathi.SessionBusy):
        session.run("again")
    leave.set()
    list(turn)
    assert seen == ["ada"]


# The permission callback


def drops(answer, *more, **options):
    """Calls `drop` once and once per item of `more`, with `answer` as the callback: what ran, and the results."""
    ran = []

    @sarathi.tool
    def drop(table: str):
        """Drop a table."""
        ran.append(table)

    replies = [use("drop", table=t) for t in ("t", *more)]
    return ran, results(replies, drop, mode="default", permissions=answer, **options)


def test_the_callback_decides():
    asked = []

    def answer(tool, arguments):
        asked.append((tool, arguments))
        return "allow" if arguments["table"] == "t" else "deny"

    ran, [first, second] = drops(answer, "u")
    assert asked == [("drop", {"table": "t"}), ("drop", {"table": "u"})]
    assert ran == ["t"]
    assert not first[0]
    assert second[0] and "denied" in second[1]


def test_always_is_asked_once():
    asked = []

    def answer(tool, arguments):
        asked.append(tool)
        return "always"

    ran, _ = drops(answer, "t")
    assert ran == ["t", "t"]
    assert asked == ["drop"]


@pytest.mark.parametrize(("subject", "questions"), [("path", ["a", "b"]), (None, ["a", "a", "b"])])
def test_always_covers_the_subject(subject, questions):
    asked = []

    def answer(tool, arguments):
        asked.append(arguments["path"])
        return "always"

    @sarathi.tool(subject=subject)
    def write(path: str, text: str):
        """Write a file."""

    calls = [("a", "1"), ("a", "2"), ("b", "3")]
    replies = [use("write", path=path, text=text) for path, text in calls]
    results(replies, write, mode="default", permissions=answer)
    assert asked == questions


def test_an_async_callback():
    loops = []

    async def answer(tool, arguments):
        await asyncio.sleep(0)
        loops.append(asyncio.get_running_loop())
        return "allow"

    ran, [(is_error, _)] = drops(answer)
    assert ran == ["t"] and not is_error

    async def main():
        @sarathi.tool
        def drop():
            """Drop."""
            ran.append("async")

        await events(agent([use("drop"), "ok"], drop, mode="default", permissions=answer).session().run_async("go"))
        assert loops[-1] is asyncio.get_running_loop()

    asyncio.run(main())
    assert ran == ["t", "async"]


@pytest.mark.parametrize("wrong", [None, True, "yes", "raise"])
def test_a_callback_without_an_answer_denies(wrong, caplog):
    def answer(tool, arguments):
        if wrong == "raise":
            raise ValueError("secret detail")
        return wrong

    ran, [(is_error, text)] = drops(answer)
    assert ran == [] and is_error
    assert "secret" not in text
    [record] = caplog.records
    assert record.name == "sarathi" and "drop" in record.getMessage()


def test_an_interrupt_ends_a_question():
    seen = []

    async def answer(tool, arguments):
        seen.append("asked")
        try:
            await asyncio.sleep(3600)
        except asyncio.CancelledError:
            seen.append("cancelled")
            raise

    @sarathi.tool
    def drop():
        """Drop."""
        seen.append("ran")

    async def main():
        session = agent([use("drop"), "one"], drop, mode="default", permissions=answer).session()
        turn = session.run_async("go")
        reader = asyncio.create_task(events(turn))
        await until(lambda: seen)
        session.interrupt()
        async with asyncio.timeout(WAIT):
            await reader
        assert turn.outcome == "interrupted"
        await until(lambda: len(seen) == 2)

    asyncio.run(main())
    assert seen == ["asked", "cancelled"]


def test_wrong_callbacks():
    def answers(tool, arguments):
        yield "allow"

    with pytest.raises(TypeError, match="must be a function"):
        agent([], permissions="allow")
    with pytest.raises(TypeError, match="not yield"):
        agent([], permissions=answers)


EXIT = """
import asyncio, sarathi, threading, time
inside = threading.Event()
@sarathi.tool(read_only=True)
{tool}
model = sarathi.ScriptedModel([{{"type": "tool_use", "name": "wait", "input": {{}}}}, "ok"])
session = sarathi.Agent(model=model, system="", tools=[wait]).session()
async def main():
    turn = session.run_async("go")
    while not inside.is_set():
        await asyncio.sleep(0.005)
{end}
"""
PLAIN = "def wait():\n    'Wait.'\n    inside.set()\n    time.sleep(0.5)"
ASYNC = "async def wait():\n    'Wait.'\n    inside.set()\n    await asyncio.sleep(3600)"


@pytest.mark.parametrize("tool", [PLAIN, ASYNC], ids=["plain", "async"])
@pytest.mark.parametrize(
    "end", ["asyncio.run(main())", "turn = session.run('go')\ninside.wait(20)"], ids=["loop", "run"]
)
def test_python_can_exit_during_a_turn(tool, end):
    code = EXIT.format(tool=tool, end=end)
    done = subprocess.run([sys.executable, "-c", code], check=False, capture_output=True, text=True, timeout=30)
    assert (done.returncode, done.stderr) == (0, "")


# Each gives up the GIL again and again, for longer than the exit waits: Python then ends its thread.
BUSY = "    'Wait.'\n    inside.set()\n    for _ in range(5000):\n        time.sleep(0.001)"


@pytest.mark.parametrize("tool", ["def wait():\n" + BUSY, "async def wait():\n" + BUSY], ids=["plain", "async"])
def test_python_can_exit_while_a_tool_goes_on(tool):
    code = EXIT.format(tool=tool, end="turn = session.run('go')\ninside.wait(20)")
    done = subprocess.run([sys.executable, "-c", code], check=False, capture_output=True, text=True, timeout=30)
    assert (done.returncode, done.stderr) == (0, "")
