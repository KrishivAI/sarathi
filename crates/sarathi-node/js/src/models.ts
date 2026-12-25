// SPDX-License-Identifier: Apache-2.0

import { SarathiError } from "./errors.js";

/** A model for an agent, made by `anthropic`, `openai` or `scriptedModel`. */
export interface Model {
  readonly provider: string;
  readonly name: string;
}

/** Options of a model behind an API. */
export interface HostedOptions {
  /** The API key. Without it and without `baseUrl`, the provider's environment variable. */
  apiKey?: string;
  /** The most tokens of one answer; 8192 if not given. */
  maxTokens?: number;
  /** Another server that speaks the provider's protocol. The environment's key is not sent to it. */
  baseUrl?: string;
}

/** A reply of a scripted model: a text, a content block, or a list of blocks, in Anthropic's form. */
export type ScriptedReply = string | Record<string, unknown> | Record<string, unknown>[];

/** What the native half reads. Kept apart from the models, so that printing one does not show its key. */
const configs = new WeakMap<Model, object>();

function model(provider: string, name: string, config: object): Model {
  const model = Object.freeze({ provider, name });
  configs.set(model, config);
  return model;
}

function hosted(
  kind: "anthropic" | "openai",
  title: string,
  variable: string,
  name: string,
  options: HostedOptions,
): Model {
  const { apiKey, maxTokens, baseUrl } = options;
  const key = apiKey ?? (baseUrl === undefined ? process.env[variable] : undefined) ?? "";
  // Checked here: an error of the native half would quote it.
  if (typeof key !== "string") throw new SarathiError("`apiKey` is not a string");
  if (key === "" && baseUrl === undefined) {
    throw new SarathiError(`${title} needs an API key: pass \`apiKey\` or set ${variable}`);
  }
  return model(kind, name, { kind, name, apiKey: key, maxTokens: whole("maxTokens", maxTokens), baseUrl });
}

/** A Claude model. The key is `apiKey` or the variable ANTHROPIC_API_KEY. */
export function anthropic(name: string, options: HostedOptions = {}): Model {
  return hosted("anthropic", "Anthropic", "ANTHROPIC_API_KEY", name, options);
}

/** A model of OpenAI, or of a server with its protocol. The key is `apiKey` or the variable OPENAI_API_KEY. */
export function openai(name: string, options: HostedOptions = {}): Model {
  return hosted("openai", "OpenAI", "OPENAI_API_KEY", name, options);
}

/** A model for tests: it gives these replies in order, one for each call of the model. */
export function scriptedModel(replies: ScriptedReply[]): Model {
  return model("scripted", "scripted", { kind: "scripted", replies: structuredClone(replies) });
}

/** @internal */
export function modelConfig(model: Model): object {
  const config = configs.get(model);
  if (config === undefined) {
    throw new SarathiError("`model` is not a model: use `anthropic`, `openai` or `scriptedModel`");
  }
  return config;
}

/** @internal Checks a count, which JSON would turn into `null` if it were not a number. */
export function whole(name: string, value: number | undefined): number | undefined {
  if (value !== undefined && !(Number.isInteger(value) && value > 0 && value < 2 ** 32)) {
    throw new SarathiError(`\`${name}\` is not a whole number above 0`);
  }
  return value;
}
