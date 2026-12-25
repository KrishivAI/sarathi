// SPDX-License-Identifier: Apache-2.0

import { expect, test, vi } from "vitest";

import { type Addon, setAddon } from "../src/host.js";
import { Agent, scriptedModel, tool } from "../src/index.js";

test("the first agent loads the addon, once", () => {
  const load = vi.fn(() => ({ SarathiAgent: class {} }) as unknown as Addon);
  setAddon(load);
  const model = scriptedModel([]);
  tool({ name: "t", description: "d", input: { type: "object" }, run: () => "" });
  expect(load).not.toHaveBeenCalled();
  new Agent({ model });
  new Agent({ model });
  expect(load).toHaveBeenCalledOnce();
});

test("without a host the first agent says what is missing", async () => {
  vi.resetModules();
  const fresh = await import("../src/index.js");
  expect(() => new fresh.Agent({ model: fresh.scriptedModel([]) })).toThrow(
    "its host did not call `setAddon`",
  );
});
