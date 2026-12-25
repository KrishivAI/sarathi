// SPDX-License-Identifier: Apache-2.0
// The turns every binding must answer with the same events: `sarathi-binding/tests/parity.json`.

import { readFileSync } from "node:fs";

import { expect, test } from "vitest";

import { type AgentOptions, type ScriptedReply, tool } from "../src/index.js";
import { collect, session } from "./helpers.js";

interface Script {
  name: string;
  mode: AgentOptions["mode"];
  max_steps?: number;
  permission?: "allow" | "deny";
  replies: ScriptedReply[];
  turns: { prompt: string; reply: string; events: unknown[] }[];
}

const file = new URL("../../../sarathi-binding/tests/parity.json", import.meta.url);
const parity: { differ: string[]; scripts: Script[] } = JSON.parse(readFileSync(file, "utf8"));

const integer = { type: "integer" };
const none = { type: "object", properties: {}, additionalProperties: false };
const two = { type: "object", properties: { a: integer, b: integer }, required: ["a", "b"] };
const tools = [
  tool({
    name: "add",
    description: "Add.",
    input: two,
    readOnly: true,
    run: (input) => {
      const { a, b } = input as { a: number; b: number };
      return a + b;
    },
  }),
  tool({
    name: "fail",
    description: "Fail.",
    input: none,
    readOnly: true,
    run: () => {
      throw new Error("broken");
    },
  }),
  tool({
    name: "record",
    description: "Record.",
    input: none,
    readOnly: true,
    run: () => ({ text: "ü", none: null }),
  }),
  tool({ name: "write", description: "Write.", input: none, run: () => "written" }),
];

/** The value without the fields that differ by run. A tool's input is the script's own: nothing in it differs. */
function same(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(same);
  // The languages differ in the spaces.
  if (typeof value === "string" && value.startsWith("{")) return JSON.parse(value);
  if (typeof value !== "object" || value === null) return value;
  const fields = Object.entries(value).filter(([name]) => !parity.differ.includes(name));
  return Object.fromEntries(fields.map(([name, field]) => [name, name === "input" ? field : same(field)]));
}

test("there are scripts", () => {
  expect(parity.scripts).not.toHaveLength(0);
});

test.each(parity.scripts)("parity: $name", async (script) => {
  const { name: _, mode, permission, max_steps: maxSteps, replies, turns: expected, ...unknown } = script;
  expect(unknown).toEqual({});
  expect(expected).not.toHaveLength(0);
  const options: Partial<AgentOptions> = { system: "Test.", tools, mode };
  if (maxSteps !== undefined) options.maxSteps = maxSteps;
  if (permission) options.permissions = () => permission;
  const running = await session(replies, options);
  const turns = [];
  for (const { prompt } of expected) {
    const turn = running.run(prompt);
    const events = (await collect(turn)).map(same);
    turns.push({ prompt, reply: turn.reply ?? null, events });
  }
  expect(turns).toEqual(expected);
});
