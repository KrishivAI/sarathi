// SPDX-License-Identifier: Apache-2.0

import { answering } from "./calls.js";
import { SarathiError, ToolError } from "./errors.js";
import { toJson } from "./json.js";
import type { NativeFunction } from "./native.js";

/** What a tool's function gets besides its input. */
export interface ToolContext {
  /** Aborts when the turn no longer wants the result: on an interrupt, or when its reader goes away. */
  signal: AbortSignal;
}

/** A tool's description and function. */
export interface ToolOptions<Input> {
  name: string;
  description: string;
  /** The JSON Schema of the input, an object. The model reads it; the input is checked only by `parse`. */
  input: Record<string, unknown>;
  /** Checks the input and gives it its type. The model reads what it throws. */
  parse?: (input: unknown) => Input | Promise<Input>;
  /** The tool changes nothing: it runs without a question, and beside other such tools. */
  readOnly?: boolean;
  /** The tool changes files: the mode `accept_edits` allows it. */
  edits?: boolean;
  /** The kind of evidence that a result is. */
  evidence?: string;
  /** The input field that permission rules look at. */
  subject?: string;
  /**
   * Does the work. A string is the result as it is, `undefined` is an empty one, and any other value is its JSON.
   * Throw a `ToolError` to choose what the model reads.
   */
  run: (input: Input, context: ToolContext) => unknown;
}

/** A tool for an agent, made by `tool`. */
export interface Tool {
  readonly name: string;
}

/** Hears of an error in a tool that was no `ToolError`. The model reads only its name and message. */
export type OnToolError = (error: unknown, tool: string) => void;

interface Internals {
  config: object;
  answer(input: string, signal: AbortSignal, onToolError?: OnToolError): Promise<string>;
}

const tools = new WeakMap<Tool, Internals>();

/**
 * Makes a tool out of a function.
 *
 * @throws SarathiError if `run` is no function or `input` is not JSON
 */
export function tool<Input = Record<string, unknown>>(options: ToolOptions<Input>): Tool {
  const { run, parse, input, ...rest } = options;
  if (typeof run !== "function") throw new SarathiError(`tool \`${rest.name}\`: \`run\` is not a function`);
  const { name, description, readOnly, edits, evidence, subject } = rest;
  const tool = Object.freeze({ name });
  tools.set(tool, {
    config: { name, description, readOnly, edits, evidence, subject, input: schemaCopy(name, input) },
    async answer(text, signal, onToolError) {
      let ok: string | undefined;
      try {
        const value: unknown = JSON.parse(text);
        const result = await run(parse ? await parse(value) : (value as Input), { signal });
        ok = resultText(result);
      } catch (error) {
        if (error instanceof ToolError) return toJson({ error: guarded(() => String(error.message)) }) ?? "";
        // A stopped call often ends with the signal's error, which is no news.
        if (!signal.aborted) report(onToolError, error, name);
        return toJson({ thrown: describe(error) }) ?? "";
      }
      return toJson({ ok }) ?? "";
    },
  });
  return tool;
}

function schemaCopy(name: string, input: unknown): unknown {
  try {
    const copy = structuredClone(input);
    toJson(copy);
    return copy;
  } catch (error) {
    throw new SarathiError(`tool \`${name}\`: \`input\` is not JSON: ${describe(error)}`);
  }
}

function resultText(result: unknown): string {
  if (typeof result === "string") return result;
  if (result === undefined) return "";
  let text: string | undefined;
  try {
    text = toJson(result);
  } catch (error) {
    throw new ToolError(`the tool's result is not JSON: ${describe(error)}`);
  }
  if (text === undefined) throw new ToolError(`the tool's result is not JSON: it is a ${typeof result}`);
  return text;
}

/** An error's class and message. */
function describe(error: unknown): string {
  return guarded(() => (error instanceof Error ? `${error.name}: ${error.message}` : String(error)));
}

/** The text that `read` gets out of an error, which can be any value, with any getters. */
function guarded(read: () => string): string {
  try {
    return read();
  } catch {
    return "the tool failed";
  }
}

function report(onToolError: OnToolError | undefined, error: unknown, tool: string): void {
  try {
    onToolError?.(error, tool);
  } catch {
    // The turn goes on without its log line.
  }
}

/** @internal A tool's options and function for the native half. */
export function toolInternals(
  tool: Tool,
  onToolError?: OnToolError,
): { config: object; call: NativeFunction } {
  const internals = tools.get(tool);
  if (internals === undefined) throw new SarathiError("`tools` has a value that `tool` did not make");
  return {
    config: internals.config,
    call: answering((input, signal) => internals.answer(input, signal, onToolError)),
  };
}
