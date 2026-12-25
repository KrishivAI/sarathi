// SPDX-License-Identifier: Apache-2.0
// The built package with its addon, and what the programs share.

import { createRequire } from "node:module";

import { setAddon } from "../../dist/host.js";
import { Agent, scriptedModel, tool } from "../../dist/index.js";

setAddon(() => createRequire(import.meta.url)(process.env.SARATHI_ADDON));

export const use = (name) => ({ type: "tool_use", name, input: {} });

/** A session whose tools are `run`, by name. */
export function session(replies, run, options) {
  const input = { type: "object" };
  const tools = Object.entries(run).map(([name, run]) =>
    tool({ name, description: "A tool.", input, readOnly: true, run }),
  );
  return new Agent({ model: scriptedModel(replies), tools, ...options }).session();
}

/** Reads a turn until its tool runs. */
export async function untilTool(turn) {
  for (;;) {
    const { value, done } = await turn.next();
    if (done) throw new Error("no tool ran");
    if (value.type === "tool_started") return;
  }
}
