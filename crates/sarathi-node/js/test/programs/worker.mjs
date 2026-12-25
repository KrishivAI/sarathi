// SPDX-License-Identifier: Apache-2.0
// A worker thread with a session of its own. It ends by itself, or its parent ends it while a tool runs.

import { parentPort, threadId, workerData } from "node:worker_threads";

import { session, untilTool, use } from "./sarathi.mjs";

const { stay, store } = workerData;
const thread = () => (stay ? new Promise(() => {}) : `thread ${threadId}`);
const own = await session([use("thread"), "done"], { thread }, { store });
const turn = own.run("go");
if (stay) {
  await untilTool(turn);
  parentPort.postMessage({ id: own.id });
  await turn.next();
} else {
  const previews = [];
  for await (const event of turn) if (event.type === "tool_finished") previews.push(event.preview);
  parentPort.postMessage({ previews, reply: turn.reply, threadId });
}
