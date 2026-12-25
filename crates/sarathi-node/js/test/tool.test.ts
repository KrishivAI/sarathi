// SPDX-License-Identifier: Apache-2.0

import { expect, test, vi } from "vitest";

import { type AgentOptions, SarathiError, type Tool, ToolError, tool } from "../src/index.js";
import { call, collect, finished, session } from "./helpers.js";

const input = { type: "object", properties: { a: { type: "number" }, path: { type: "string" } } };

function make(run: (input: Record<string, unknown>) => unknown, more: object = {}): Tool {
  return tool({ name: "t", description: "A tool.", input, readOnly: true, ...more, run });
}

async function result(one: Tool, options: Partial<AgentOptions> = {}, given: unknown = { a: 2 }) {
  const chat = await session([call("t", given), "end"], { tools: [one], ...options });
  return finished(await collect(chat.run("go")))[0];
}

test.each([
  ["text", "text"],
  [undefined, ""],
  [{ sum: 5 }, '{"sum":5}'],
  [null, "null"],
  ["\ud800\\ud800", "\ufffd\\ud800"],
])("the result %j is the text %j", async (value, preview) => {
  expect(await result(make(() => value))).toEqual({ is_error: false, preview });
});

test("a tool gets the model's input", async () => {
  const run = vi.fn(async ({ a }: Record<string, unknown>) => Number(a) + 1);
  expect(await result(make(run))).toEqual({ is_error: false, preview: "3" });
  expect(run.mock.calls[0]?.[0]).toEqual({ a: 2 });
});

test("parse checks the input and gives it its type", async () => {
  const parse = async (value: unknown): Promise<{ a: number }> => {
    const { a } = value as { a?: unknown };
    if (typeof a !== "number") throw new TypeError("a is not a number");
    return { a: a * 10 };
  };
  const one = tool({ name: "t", description: "d", input, readOnly: true, parse, run: ({ a }) => a });
  expect(await result(one)).toEqual({ is_error: false, preview: "20" });
  const wrong = await result(one, {}, {});
  expect(wrong?.is_error).toBe(true);
  expect(wrong?.preview).toContain("TypeError: a is not a number");
});

test("a ToolError is what the model reads, and nobody else hears of it", async () => {
  const onToolError = vi.fn();
  const one = make(() => {
    throw new ToolError("no such file");
  });
  expect(await result(one, { onToolError })).toEqual({ is_error: true, preview: "no such file" });
  expect(onToolError).not.toHaveBeenCalled();
});

test("another error is its name and message, and goes to onToolError", async () => {
  const error = new RangeError("too far");
  const onToolError = vi.fn(() => {
    throw new Error("the logger is broken");
  });
  const one = make(() => {
    throw error;
  });
  const answer = await result(one, { onToolError });
  expect(answer?.is_error).toBe(true);
  expect(answer?.preview).toContain("RangeError: too far");
  expect(answer?.preview).not.toContain("tool.test");
  expect(onToolError.mock.calls).toEqual([[error, "t"]]);
});

test("a thrown value of any kind is an error of the tool", async () => {
  const hostile = {
    toString() {
      throw new Error("no");
    },
  };
  for (const value of ["text", undefined, hostile]) {
    const one = make(() => Promise.reject(value));
    expect((await result(one))?.is_error).toBe(true);
  }
});

test("a ToolError whose message throws is an error of the tool", async () => {
  const error = new ToolError();
  Object.defineProperty(error, "message", {
    get() {
      throw new Error("no");
    },
  });
  const one = make(() => Promise.reject(error));
  expect(await result(one)).toEqual({ is_error: true, preview: "the tool failed" });
});

test("a result without JSON is an error", async () => {
  const cycle: Record<string, unknown> = {};
  cycle.self = cycle;
  for (const value of [cycle, 1n, () => 1, Symbol("s")]) {
    const answer = await result(make(() => value));
    expect(answer?.is_error).toBe(true);
    expect(answer?.preview).toContain("the tool's result is not JSON");
  }
});

test("a tool is a copy of its options", async () => {
  const schema = { type: "object" };
  const one = tool({ name: "t", description: "d", input: schema, readOnly: true, run: () => "ok" });
  schema.type = "nonsense";
  expect(await result(one)).toEqual({ is_error: false, preview: "ok" });
});

test("a schema that is not JSON is refused", () => {
  const cycle: Record<string, unknown> = {};
  cycle.self = cycle;
  for (const input of [cycle, { a: 1n }, { a: () => 1 }]) {
    expect(() => tool({ name: "t", description: "d", input, run: () => "" })).toThrow(SarathiError);
  }
});

test("a permission question has the tool and its input", async () => {
  const run = vi.fn(() => "done");
  const permissions = vi.fn(async () => "allow" as const);
  await result(make(run, { readOnly: false }), { permissions });
  expect(permissions.mock.calls[0]?.slice(0, 2)).toEqual(["t", { a: 2 }]);
  expect(run).toHaveBeenCalledOnce();
});

test.each([
  ["deny", () => "deny"],
  ["a throw", () => Promise.reject(new Error("no"))],
  ["true", () => true],
  ["a list", () => ["allow"]],
  ["a boxed string", () => Object("allow")],
  ["a hostile answer", () => Object.create(null)],
  ["nobody to ask", undefined],
])("%s keeps the tool from running", async (_name, permissions) => {
  const run = vi.fn();
  const answer = await result(make(run, { readOnly: false }), {
    permissions: permissions as AgentOptions["permissions"],
  });
  expect(answer?.is_error).toBe(true);
  expect(run).not.toHaveBeenCalled();
});

test("always asks once", async () => {
  const permissions = vi.fn(() => "always" as const);
  const chat = await session([call("t"), call("t"), "end"], {
    tools: [make(() => "ok", { readOnly: false })],
    permissions,
  });
  expect(finished(await collect(chat.run("go")))).toHaveLength(2);
  expect(permissions).toHaveBeenCalledOnce();
});

test("sessions of one agent run their tools side by side", async () => {
  const both = Promise.withResolvers<void>();
  let running = 0;
  const one = make(async () => {
    running += 1;
    if (running === 2) both.resolve();
    await both.promise;
    return "met";
  });
  const chats = await Promise.all([1, 2].map(() => session([call("t"), "end"], { tools: [one] })));
  expect(await Promise.all(chats.map((chat) => chat.ask("go")))).toEqual(["end", "end"]);
});
