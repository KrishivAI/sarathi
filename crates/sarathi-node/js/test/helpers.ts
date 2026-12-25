// SPDX-License-Identifier: Apache-2.0

import {
  Agent,
  type AgentOptions,
  type Event,
  type ScriptedReply,
  scriptedModel,
  tool,
} from "../src/index.js";

export type Done = Extract<Event, { type: "done" }>;

export function call(name: string, input: unknown = {}): Record<string, unknown> {
  return { type: "tool_use", name, input };
}

export function session(replies: ScriptedReply[], options: Partial<AgentOptions> = {}) {
  return new Agent({ model: scriptedModel(replies), ...options }).session();
}

export async function collect(turn: AsyncIterable<Event>): Promise<Event[]> {
  const events: Event[] = [];
  for await (const event of turn) events.push(event);
  return events;
}

export function finished(events: Event[]): { is_error: boolean; preview: string }[] {
  return events
    .filter((event) => event.type === "tool_finished")
    .map(({ is_error, preview }) => ({ is_error, preview }));
}

/** A tool that runs until it is stopped, and its two moments. */
export function endless(name = "wait") {
  const started = Promise.withResolvers<void>();
  const stopped = Promise.withResolvers<void>();
  const wait = tool({
    name,
    description: "A tool.",
    input: { type: "object" },
    readOnly: true,
    run: (_input, { signal }) =>
      new Promise((_, reject) => {
        signal.addEventListener("abort", () => {
          stopped.resolve();
          reject(signal.reason);
        });
        started.resolve();
      }),
  });
  return { wait, started: started.promise, stopped: stopped.promise };
}
