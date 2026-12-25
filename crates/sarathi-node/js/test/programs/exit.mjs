// SPDX-License-Identifier: Apache-2.0
// Ends by itself, or not, in the way the first argument names. Nothing here but Sarathi can keep the process running.

import { session, untilTool, use } from "./sarathi.mjs";

const [, , how, store] = process.argv;
const forever = () => new Promise(() => {});
const permissions = () => "allow";

if (how === "unused") {
  globalThis.held = await session([], { forever }, { permissions });
  console.log("started");
} else if (how === "idle") {
  const idle = await session(["hi"], { forever }, { permissions });
  console.log(await idle.ask("go"));
} else if (how === "next" || how === "ask") {
  // The timer does not hold the process. Only the call that waits for the turn does.
  const slow = () => new Promise((resolve) => setTimeout(resolve, 300, "slow").unref());
  const waiting = await session([use("slow"), "done"], { slow });
  if (how === "ask") {
    console.log(await waiting.ask("go"));
  } else {
    const turn = waiting.run("go");
    for await (const _ of turn);
    console.log(turn.reply);
  }
} else if (how === "unread") {
  const left = await session([use("forever"), "too far"], { forever }, { store });
  const turn = left.run("go");
  await untilTool(turn);
  console.log(left.id);
  // Held to the end, so that no collection ends the turn before.
  globalThis.held = [left, turn];
} else if (how === "killed") {
  const die = () => process.kill(process.pid, "SIGKILL");
  const killed = await session([use("die")], { die }, { store });
  process.stdout.write(killed.id, () => killed.ask("go"));
  setInterval(() => {}, 1000);
} else {
  throw new Error(`no way to end: ${how}`);
}
