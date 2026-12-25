// SPDX-License-Identifier: Apache-2.0

/**
 * @internal
 * The JSON text of `value`, or `undefined` where it has none. A half of a surrogate pair becomes U+FFFD: JSON for
 * the native side is UTF-8, which cannot hold it.
 *
 * @throws if the value has a cycle or a bigint
 */
export function toJson(value: unknown): string | undefined {
  const text: string | undefined = JSON.stringify(value);
  // `stringify` escapes such halves and nothing else as \ud…; \\ is matched first, to skip an escaped backslash.
  return text?.replace(/\\\\|\\ud[89a-f][0-9a-f]{2}/g, (found) => (found === "\\\\" ? found : "\ufffd"));
}
