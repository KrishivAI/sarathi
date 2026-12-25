// SPDX-License-Identifier: Apache-2.0

import { getEventListeners } from "node:events";
import { existsSync, mkdtempSync, readdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setFlagsFromString } from "node:v8";
import { runInNewContext } from "node:vm";

import { expect, test, vi } from "vitest";

import { SarathiError, SessionBusyError, type ToolContext, TurnError, tool } from "../src/index.js";
import { Turn } from "../src/session.js";
import { call, collect, endless, finished, session } from "./helpers.js";

test("a turn gives its events and how it ended", async () => {
  const chat = await session(["It is 5."]);
  const turn = chat.run("What is 2+3?");
  const events = await collect(turn);
  const types = events.map((event) => event.type);
  expect(events[0]).toEqual({ type: "turn_started", turn: expect.any(Number) });
  expect(types).toContain("assistant_message");
  expect(events.at(-1)).toMatchObject({ type: "done", outcome: "finished" });
  expect([turn.outcome, turn.reply, turn.unsent]).toEqual(["finished", "It is 5.", []]);
  expect(await turn.next()).toEqual({ done: true, value: undefined });
});

test("ask gives the reply, or an error with the outcome", async () => {
  const chat = await session(["one"]);
  expect(await chat.ask("a")).toBe("one");
  const error = await chat.ask("b").catch((error: unknown) => error);
  expect(error).toBeInstanceOf(TurnError);
  expect(error).toBeInstanceOf(SarathiError);
  expect(error).toMatchObject({ name: "TurnError", outcome: "failed" });
});

test("a second turn is refused while one runs", async () => {
  const { wait, started } = endless();
  const chat = await session([call("wait")], { tools: [wait] });
  const turn = chat.run("a");
  await started;
  expect(() => chat.run("b")).toThrow(SessionBusyError);
  await expect(chat.ask("b")).rejects.toThrow(SessionBusyError);
  chat.interrupt();
  expect((await collect(turn)).at(-1)).toMatchObject({ outcome: "interrupted" });
});

test("leaving the loop interrupts the turn and makes room for the next", async () => {
  const { wait, started, stopped } = endless();
  const chat = await session([call("wait"), "next"], { tools: [wait] });
  for await (const event of chat.run("a")) {
    if (event.type === "tool_started") {
      await started;
      break;
    }
  }
  expect(() => chat.steer("lost")).toThrow(SarathiError);
  expect(await chat.ask("b")).toBe("next");
  await stopped;
});

test("return ends a pending next", async () => {
  const { wait, started } = endless();
  const chat = await session([call("wait")], { tools: [wait] });
  const turn = chat.run("a");
  await started;
  const rest = collect(turn);
  expect(await turn.return()).toEqual({ done: true, value: undefined });
  await rest;
  expect(await turn.next()).toEqual({ done: true, value: undefined });
});

test("return before the turn has started ends a pending next", async () => {
  const chat = await session(Array.from({ length: 20 }, () => "hi"));
  for (let ticks = 0; ticks < 10; ticks += 1) {
    const turn = chat.run("a");
    const next = turn.next();
    for (let tick = 0; tick < ticks; tick += 1) await Promise.resolve();
    await turn.return();
    const { done, value } = await next;
    expect(done ? value : "event").toBe(done ? undefined : "event");
    expect(await turn.next()).toEqual({ done: true, value: undefined });
  }
});

test("overlapping calls of next are answered in order", async () => {
  const chat = await session(["hi"]);
  const turn = chat.run("a");
  const results = await Promise.all(Array.from({ length: 20 }, () => turn.next()));
  const types = results.map((result) => result.value?.type);
  const end = types.indexOf("done");
  expect(types[0]).toBe("turn_started");
  expect(end).toBeGreaterThan(0);
  expect(types.slice(end + 1).every((type) => type === undefined)).toBe(true);
});

test("a signal interrupts the turn, which still ends with done", async () => {
  const { wait, started, stopped } = endless();
  const chat = await session([call("wait"), call("wait")], { tools: [wait] });
  const controller = new AbortController();
  const turn = collect(chat.run("a", { signal: controller.signal }));
  await started;
  controller.abort();
  await stopped;
  expect((await turn).at(-1)).toMatchObject({ type: "done", outcome: "interrupted" });
});

test("a turn that is over has left its signal", async () => {
  const chat = await session(["one", "two", "three"]);
  const { signal } = new AbortController();
  const listeners = () => getEventListeners(signal, "abort").length;
  const read = chat.run("a", { signal });
  expect(listeners()).toBe(1);
  await collect(read);
  expect(listeners()).toBe(0);
  const left = chat.run("b", { signal });
  expect(listeners()).toBe(1);
  await left.return();
  expect(listeners()).toBe(0);
  const answer = chat.ask("c", { signal });
  expect(listeners()).toBe(1);
  await answer;
  expect(listeners()).toBe(0);
});

test("an error of the native half ends the turn's events", async () => {
  const broken = () => {
    throw new Error(JSON.stringify({ code: "error", message: "broken" }));
  };
  const detach = vi.fn();
  const turn = new Turn(
    { next: async () => broken(), answer: async () => broken(), end: broken, interrupt() {}, close() {} },
    detach,
  );
  await expect(turn.next()).rejects.toThrow(new SarathiError("broken"));
  expect(detach).toHaveBeenCalledOnce();
  expect(await turn.next()).toEqual({ done: true, value: undefined });
  expect(() => turn.outcome).toThrow(SarathiError);
});

test("an interrupted turn gives back what the model did not see", async () => {
  const { wait, started } = endless();
  const chat = await session([call("wait")], { tools: [wait] });
  const turn = chat.run("a");
  await started;
  chat.steer("more");
  chat.interrupt();
  await collect(turn);
  expect([turn.outcome, turn.unsent]).toEqual(["interrupted", ["more"]]);
});

test("an interrupted turn does not wait for a tool that has not heard", async () => {
  const started = Promise.withResolvers<void>();
  const late = Promise.withResolvers<string>();
  const slow = tool({
    name: "slow",
    description: "Does not hear the signal.",
    input: { type: "object" },
    readOnly: true,
    run: () => {
      started.resolve();
      return late.promise;
    },
  });
  const chat = await session([call("slow"), "next"], { tools: [slow] });
  const turn = chat.run("a");
  await started.promise;
  chat.interrupt();
  const events = await collect(turn);
  expect(turn.outcome).toBe("interrupted");
  expect(finished(events)).toMatchObject([{ is_error: true }]);
  late.resolve("too late");
  expect(await chat.ask("b")).toBe("next");
});

test("an aborted signal starts nothing", async () => {
  const chat = await session(["one"]);
  const signal = AbortSignal.abort(new Error("too late"));
  expect(() => chat.run("a", { signal })).toThrow("too late");
  await expect(chat.ask("a", { signal })).rejects.toThrow("too late");
  expect(await chat.ask("a")).toBe("one");
});

test.each([
  ["null", null],
  ["a controller", new AbortController()],
  ["half a signal", { throwIfAborted() {} }],
])("a signal that is none starts nothing: %s", async (_, value) => {
  const chat = await session(["one"]);
  const signal = value as unknown as AbortSignal;
  const wrong = new TypeError("`signal` is not an AbortSignal");
  expect(() => chat.run("a", { signal })).toThrow(wrong);
  expect(() => chat.finish({ signal })).toThrow(wrong);
  await expect(chat.ask("a", { signal })).rejects.toThrow(wrong);
  expect(await chat.ask("a")).toBe("one");
});

test("ask is interrupted by its signal", async () => {
  const { wait, started } = endless();
  const chat = await session([call("wait")], { tools: [wait] });
  const controller = new AbortController();
  const answer = chat.ask("a", { signal: controller.signal });
  const failed = expect(answer).rejects.toMatchObject({ name: "TurnError", outcome: "interrupted" });
  await started;
  controller.abort();
  await failed;
});

test("an interrupt ends a turn whose tool or question never settles", async () => {
  for (const asks of [false, true]) {
    const started = Promise.withResolvers<AbortSignal>();
    const hang = (signal: AbortSignal) => {
      started.resolve(signal);
      return new Promise<never>(() => {});
    };
    const stuck = tool({
      name: "stuck",
      description: "Never ends.",
      input: { type: "object" },
      readOnly: !asks,
      run: (_input, { signal }) => hang(signal),
    });
    const permissions = (_tool: string, _input: unknown, { signal }: ToolContext) => hang(signal);
    const chat = await session([call("stuck"), "next"], { tools: [stuck], permissions });
    const turn = collect(chat.run("a"));
    const signal = await started.promise;
    chat.interrupt();
    expect((await turn).at(-1)).toMatchObject({ type: "done", outcome: "interrupted" });
    await vi.waitFor(() => expect(signal.aborted).toBe(true));
    expect(await chat.ask("b")).toBe("next");
  }
});

test("steering needs a running turn", async () => {
  const chat = await session(["one"]);
  expect(() => chat.steer("x")).toThrow(SarathiError);
  chat.interrupt();
});

test("half a surrogate pair in the text is replaced", async () => {
  const chat = await session(["a\ud800b", "c"]);
  expect(await chat.ask("x\udfffy")).toBe("a\ufffdb");
});

test("the log of a session is in the store under its id", async () => {
  const store = join(mkdtempSync(join(tmpdir(), "sarathi-")), "logs");
  const chat = await session(["one"], { store });
  await chat.ask("a");
  expect(existsSync(store)).toBe(true);
  expect(readdirSync(store, { recursive: true }).join()).toContain(chat.id);
});

test("a turn that nobody holds is interrupted when it is collected", async () => {
  setFlagsFromString("--expose-gc");
  const gc: () => void = runInNewContext("gc");
  const { wait, started, stopped } = endless();
  const chat = await session([call("wait"), "next"], { tools: [wait] });
  // A long-lived signal does not keep the turn alive.
  const { signal } = new AbortController();
  (() => void chat.run("a", { signal }))();
  await started;
  const timer = setInterval(gc, 10);
  await stopped;
  await vi.waitFor(() => expect(getEventListeners(signal, "abort")).toHaveLength(0), 5_000);
  clearInterval(timer);
  expect(await chat.ask("b")).toBe("next");
});
