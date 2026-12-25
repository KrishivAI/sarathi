// SPDX-License-Identifier: Apache-2.0

import { answering } from "./calls.js";
import { native, nativeAsync } from "./errors.js";
import { toJson } from "./json.js";
import { type Model, modelConfig, whole } from "./models.js";
import { addon, type NativeFunction, type SarathiAgent } from "./native.js";
import { Session } from "./session.js";
import { type OnToolError, type Tool, type ToolContext, toolInternals } from "./tool.js";

/** An answer to a permission question; `always` holds for the session. */
export type Permission = "allow" | "always" | "deny";

/** Which tools run without a question. */
export type Mode = "default" | "accept_edits" | "plan" | "bypass";

/** Options of an agent. */
export interface AgentOptions {
  model: Model;
  system?: string;
  tools?: Tool[];
  /** Answers the questions whether a tool may run. A throw, or any other answer, denies. */
  permissions?: (tool: string, input: unknown, context: ToolContext) => Permission | Promise<Permission>;
  mode?: Mode;
  /** The folder of the sessions' logs. Without it a session is only in memory. */
  store?: string;
  /** The most model calls of one turn. */
  maxSteps?: number;
  onToolError?: OnToolError;
}

/** A model, its instructions and its tools. Sessions start from it. */
export class Agent {
  readonly #native: SarathiAgent;
  readonly #tools: NativeFunction[];
  readonly #permissions?: NativeFunction;

  /** @throws SarathiError if an option is wrong */
  constructor(options: AgentOptions) {
    const { model, system, tools = [], permissions, mode, store, maxSteps, onToolError } = options;
    const internals = tools.map((tool) => toolInternals(tool, onToolError));
    const config = toJson({
      model: modelConfig(model),
      system,
      mode,
      store,
      maxSteps: whole("maxSteps", maxSteps),
      tools: internals.map((tool) => tool.config),
    });
    const { SarathiAgent } = addon();
    this.#native = native(() => new SarathiAgent(config ?? ""));
    this.#tools = internals.map((tool) => tool.call);
    this.#permissions =
      permissions &&
      answering(async (question, signal) => {
        try {
          const { tool, input } = JSON.parse(question);
          const answer: unknown = await permissions(tool, input, { signal });
          // Only a string can allow, not a value that turns into one.
          return typeof answer === "string" ? answer : "failed";
        } catch {
          return "failed";
        }
      });
  }

  /** Starts a new session. */
  async session(): Promise<Session> {
    return new Session(await nativeAsync(() => this.#native.start(this.#tools, this.#permissions)));
  }

  /**
   * Goes on with a stored session. The agent must have the system prompt, tools, model and `store` the session was
   * started with. If `unfinished` is true, call `finish` before the next turn.
   *
   * @throws SarathiError if the store has no such session, if it was started with another system prompt or other tools, or
   * if it is still open
   * @throws TypeError if `id` is not a string
   */
  async resume(id: string): Promise<Session> {
    // Without this check `undefined` would start a new session.
    if (typeof id !== "string") throw new TypeError("the id of a session is a string");
    return new Session(await nativeAsync(() => this.#native.start(this.#tools, this.#permissions, id)));
  }
}
