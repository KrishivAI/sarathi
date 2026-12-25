# SPDX-License-Identifier: Apache-2.0
"""Runs the author's functions on Python threads, with no Rust frame below them. See call.rs."""

import asyncio
import threading


def start(run, *args):
    """Runs `run(*args)` on a daemon thread: at exit Python does not wait for it."""
    threading.Thread(target=run, args=args, name="sarathi-tool", daemon=True).start()


def plain(context, function, args, kwargs, finish):
    """Calls the function in `context`."""
    try:
        value = context.run(function, *args, **kwargs)
    except BaseException as error:  # noqa: BLE001
        finish(None, _without_this_frame(error))
    else:
        finish(value, None)


def alone(create_task, finish):
    """Runs the task to its end on a loop of its own, as `asyncio.run` does."""
    try:
        with asyncio.Runner() as runner:
            event_loop = runner.get_loop()
            value = event_loop.run_until_complete(create_task(event_loop))
    except BaseException as error:  # noqa: BLE001
        finish(None, _without_this_frame(error))
    else:
        finish(value, None)


def _without_this_frame(error):
    return error.with_traceback(error.__traceback__.tb_next)
