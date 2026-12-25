// SPDX-License-Identifier: Apache-2.0

import { createRequire } from "node:module";

import { setAddon } from "../src/host.js";

const path = process.env.SARATHI_ADDON;
if (path === undefined) throw new Error("SARATHI_ADDON is not the path of the built addon");
setAddon(() => createRequire(import.meta.url)(path));
