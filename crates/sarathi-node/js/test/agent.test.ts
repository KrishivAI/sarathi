// SPDX-License-Identifier: Apache-2.0

import { inspect } from "node:util";

import { afterEach, expect, test, vi } from "vitest";

import {
  Agent,
  type AgentOptions,
  anthropic,
  openai,
  SarathiError,
  scriptedModel,
  type Tool,
  tool,
} from "../src/index.js";

const KEY = "sk-very-secret";
const one = tool({ name: "t", description: "d", input: { type: "object" }, run: () => "" });

afterEach(() => {
  vi.unstubAllEnvs();
});

test.each<[string, Partial<AgentOptions>]>([
  ["a foreign model", { model: { provider: "anthropic", name: "x" } }],
  ["a foreign tool", { tools: [{ name: "t" } as Tool] }],
  ["two tools with one name", { tools: [one, one] }],
  ["an unknown mode", { mode: "fast" as "plan" }],
  ["no steps", { maxSteps: 0 }],
  ["steps that are no number", { maxSteps: Number.NaN }],
])("%s is refused", (_name, options) => {
  expect(() => new Agent({ model: scriptedModel([]), ...options })).toThrow(SarathiError);
});

test("a hosted model needs a key or a server", () => {
  vi.stubEnv("ANTHROPIC_API_KEY", undefined);
  vi.stubEnv("OPENAI_API_KEY", "");
  expect(() => anthropic("m")).toThrow("Anthropic needs an API key: pass `apiKey` or set ANTHROPIC_API_KEY");
  expect(() => openai("m")).toThrow("OPENAI_API_KEY");
  expect(() => anthropic("m", { apiKey: 1 as unknown as string })).toThrow(SarathiError);
  expect(() => anthropic("m", { apiKey: KEY, maxTokens: 1.5 })).toThrow(SarathiError);
  new Agent({ model: openai("m", { baseUrl: "http://localhost:1" }) });
  vi.stubEnv("ANTHROPIC_API_KEY", KEY);
  new Agent({ model: anthropic("m") });
});

test("printing shows no key", () => {
  const model = anthropic("m", { apiKey: KEY });
  const agent = new Agent({ model });
  for (const value of [model, agent]) {
    expect(inspect(value, { showHidden: true, depth: 9 })).not.toContain(KEY);
    expect(JSON.stringify(value)).not.toContain(KEY);
  }
});

test("a wrong option does not show the key", () => {
  const model = anthropic("", { apiKey: KEY });
  const error = (() => {
    try {
      new Agent({ model });
    } catch (error) {
      return error;
    }
  })();
  expect(error).toBeInstanceOf(SarathiError);
  expect(inspect(error)).not.toContain(KEY);
});

test("a wrong server is refused when the session starts", async () => {
  const agent = new Agent({ model: openai("m", { apiKey: KEY, baseUrl: "not a url" }) });
  const error = await agent.session().catch((error: unknown) => error);
  expect(error).toBeInstanceOf(SarathiError);
  expect(inspect(error)).not.toContain(KEY);
});
