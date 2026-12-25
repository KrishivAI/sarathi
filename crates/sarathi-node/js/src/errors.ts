// SPDX-License-Identifier: Apache-2.0

import type { Outcome } from "./events.js";

/** An error of Sarathi. */
export class SarathiError extends Error {
  override name = "SarathiError";
}

/** The session is running a turn, and takes no second one. */
export class SessionBusyError extends SarathiError {
  override name = "SessionBusyError";
}

/** A turn ended without a reply. */
export class TurnError extends SarathiError {
  override name = "TurnError";
  /** How the turn ended. */
  readonly outcome: Outcome;

  constructor(message: string, outcome: Outcome) {
    super(message);
    this.outcome = outcome;
  }
}

/** Throw it in a tool to tell the model what went wrong: the model reads exactly this message. */
export class ToolError extends Error {
  override name = "ToolError";
}

/** @internal The public error for what the native half threw: an error whose message is JSON. */
export function publicError(error: unknown): unknown {
  if (!(error instanceof Error)) return error;
  let fault: { code: string; message: string; outcome?: Outcome };
  try {
    fault = JSON.parse(error.message);
  } catch {
    return error;
  }
  if (fault.code === "busy") return new SessionBusyError(fault.message);
  if (fault.code === "turn") return new TurnError(fault.message, fault.outcome ?? "unknown");
  return new SarathiError(fault.message);
}

/** @internal Runs a call of the native half. */
export function native<T>(call: () => T): T {
  try {
    return call();
  } catch (error) {
    throw publicError(error);
  }
}

/** @internal Awaits a call of the native half. */
export async function nativeAsync<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await call();
  } catch (error) {
    throw publicError(error);
  }
}
