// SPDX-License-Identifier: Apache-2.0

import type { NativeFunction } from "./native.js";

/**
 * @internal
 * A function for the native half. Each call has a signal, which aborts when the turn no longer wants the answer.
 * `work` must not reject.
 */
export function answering(work: (input: string, signal: AbortSignal) => Promise<string>): NativeFunction {
  const open = new Map<number, AbortController>();
  return async (call, input) => {
    if (input === null) {
      open.get(call)?.abort();
      return "";
    }
    const controller = new AbortController();
    open.set(call, controller);
    try {
      return await work(input, controller.signal);
    } finally {
      open.delete(call);
    }
  };
}
