// SPDX-License-Identifier: Apache-2.0
// The declarations a user of the package sees, pinned in `public-api.d.ts.txt`: a change of the API shows in the diff.
// `UPDATE_PUBLIC_API=1 npm test` writes the file again.

import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { fileURLToPath } from "node:url";

import ts from "typescript";
import { expect, test } from "vitest";

const root = fileURLToPath(new URL("..", import.meta.url));
const pinned = `${root}public-api.d.ts.txt`;

/** The declarations of `index.ts`, of `host.ts` and of every source file these reach. */
function declarations(): string {
  const config = ts.getParsedCommandLineOfConfigFile(`${root}tsconfig.build.json`, undefined, {
    ...ts.sys,
    onUnRecoverableConfigFileDiagnostic: (found) => {
      throw new Error(ts.flattenDiagnosticMessageText(found.messageText, "\n"));
    },
  });
  if (config === undefined) throw new Error("no tsconfig.build.json");
  const program = ts.createProgram([`${root}src/index.ts`, `${root}src/host.ts`], {
    ...config.options,
    emitDeclarationOnly: true,
  });
  const files = new Map<string, string>();
  program.emit(undefined, (path, text) => files.set(basename(path), text), undefined, true);
  return [...files]
    .filter(([, text]) => text.trim() !== "export {};")
    .sort(([a], [b]) => (a < b ? -1 : 1))
    .map(([name, text]) => `// ---- ${name}\n${text}`)
    .join("");
}

test("the public declarations are the pinned ones", () => {
  const actual = declarations();
  if (process.env.UPDATE_PUBLIC_API) writeFileSync(pinned, actual);
  expect(actual).toBe(readFileSync(pinned, "utf8"));
}, 60_000);
