// SPDX-License-Identifier: Apache-2.0
// Stored sessions that go on, programs that must end by themselves, and worker threads.

import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { Worker } from "node:worker_threads";

import { afterEach, beforeEach, expect, test } from "vitest";

import {
  Agent,
  type AgentOptions,
  SarathiError,
  type ScriptedReply,
  type Session,
  SessionBusyError,
  scriptedModel,
  tool,
} from "../src/index.js";
import { collect, endless } from "./helpers.js";

let store: string;
beforeEach(() => {
  store = mkdtempSync(join(tmpdir(), "sarathi-"));
});
afterEach(() => rmSync(store, { recursive: true, force: true }));

const program = (name: string) => fileURLToPath(new URL(`programs/${name}.mjs`, import.meta.url));

function agent(replies: ScriptedReply[], ...names: string[]): Agent {
  const input = { type: "object" };
  const tools = names.map((name) =>
    tool({ name, description: "A tool.", input, readOnly: true, run: () => "ran again" }),
  );
  const options: AgentOptions = { model: scriptedModel(replies), tools, store };
  return new Agent(options);
}

/** The session, once the log's last owner has let go of it. */
async function resumed(agent: Agent, id: string): Promise<Session> {
  const limit = Date.now() + 15_000;
  for (;;) {
    try {
      return await agent.resume(id);
    } catch (error) {
      if (Date.now() > limit || !/locked by another writer/.test(String(error))) throw error;
      await sleep(20);
    }
  }
}

/** Checks that a turn whose owner ended in its first tool was given up there, and that its session goes on. */
async function goesOn(session: Session): Promise<void> {
  const log = readFileSync(join(store, session.id, "log.jsonl"), "utf8")
    .trim()
    .split("\n");
  const answers = log.map((line) => JSON.parse(line)).filter(({ kind }) => kind === "model.response");
  expect(answers).toHaveLength(1);
  // The end may leave the turn time to write that it was interrupted.
  if (session.unfinished) {
    const turn = session.finish();
    expect((await collect(turn)).at(-1)).toMatchObject({ type: "done", outcome: "finished" });
    expect(turn.reply).toBe("one");
  } else {
    expect(await session.ask("again")).toBe("one");
  }
  expect(session.unfinished).toBe(false);
  expect(await session.ask("and again")).toBe("two");
}

/** Runs a program to its end. One that does not end by itself is killed, which shows in `signal`. */
async function exit(how: string) {
  const child = spawn(process.execPath, [program("exit"), how, store], { timeout: 20_000 });
  let out = "";
  let err = "";
  child.stdout.on("data", (text) => {
    out += text;
  });
  child.stderr.on("data", (text) => {
    err += text;
  });
  const [code, signal] = await once(child, "close");
  return { code, signal, out: out.trim(), err };
}

test.each([
  ["unused", "started"],
  ["idle", "hi"],
  ["next", "done"],
  ["ask", "done"],
])(
  "a program ends by itself, and not too early: %s",
  async (how, out) => {
    expect(await exit(how)).toEqual({ code: 0, signal: null, out, err: "" });
  },
  30_000,
);

test("a turn that nobody reads does not hold the process, and its session goes on", async () => {
  const { out: id, ...ended } = await exit("unread");
  expect(ended).toEqual({ code: 0, signal: null, err: "" });
  await goesOn(await resumed(agent(["one", "two"], "forever"), id));
}, 30_000);

test("a turn cut short by the end of the process is finished first", async () => {
  const { out: id, signal } = await exit("killed");
  expect(signal).toBe("SIGKILL");
  const session = await resumed(agent(["done now", "next"], "die"), id);
  expect(session.id).toBe(id);
  expect(session.unfinished).toBe(true);
  expect(() => session.run("too soon")).toThrow(/finish it first/);
  await expect(session.ask("too soon")).rejects.toThrow(/finish it first/);
  expect(() => session.finish({ signal: AbortSignal.abort(new Error("no")) })).toThrow("no");
  const turn = session.finish();
  expect((await collect(turn)).at(-1)?.type).toBe("done");
  expect(turn.reply).toBe("done now");
  expect(session.unfinished).toBe(false);
  expect(() => session.finish()).toThrow(/no unfinished turn/);
  expect(await session.ask("again")).toBe("next");
}, 30_000);

test("a session goes on with its own tools only, and the turn that finishes can be interrupted", async () => {
  const { out: id } = await exit("killed");
  await expect(resumed(agent([], "other"), id)).rejects.toThrow(/another .*tools/);
  const { wait, started, stopped } = endless("die");
  const options = { model: scriptedModel(["next"]), tools: [wait], store };
  const session = await resumed(new Agent(options), id);
  const stop = new AbortController();
  const turn = session.finish({ signal: stop.signal });
  const events = collect(turn);
  await started;
  expect(() => session.finish()).toThrow(SessionBusyError);
  stop.abort();
  await stopped;
  expect((await events).at(-1)).toMatchObject({ type: "done", outcome: "interrupted" });
  expect(session.unfinished).toBe(false);
  expect(await session.ask("again")).toBe("next");
}, 30_000);

test("an open session cannot be resumed", async () => {
  const session = await agent(["one"]).session();
  await expect(agent([]).resume(session.id)).rejects.toThrow(/locked by another writer/);
  expect(await session.ask("go")).toBe("one");
});

test("a wrong id is an error", async () => {
  await expect(agent([]).resume("no id")).rejects.toThrow(SarathiError);
  await expect(agent([]).resume(undefined as unknown as string)).rejects.toThrow(TypeError);
  const { id } = await new Agent({ model: scriptedModel([]) }).session();
  await expect(agent([]).resume(id)).rejects.toThrow(SarathiError);
  await expect(new Agent({ model: scriptedModel([]) }).resume(id)).rejects.toThrow(/store/);
});

test("worker threads have sessions of their own and end by themselves", async () => {
  const workers = [1, 2, 3].map(() => new Worker(program("worker"), { workerData: {} }));
  const own = agent(["main"]).session();
  const ends = workers.map(async (worker) => {
    const exited = once(worker, "exit");
    const [message] = await once(worker, "message");
    return { ...message, code: (await exited)[0] };
  });
  for (const { previews, reply, threadId, code } of await Promise.all(ends)) {
    expect({ previews, reply, code }).toEqual({ previews: [`thread ${threadId}`], reply: "done", code: 0 });
  }
  expect(await (await own).ask("go")).toBe("main");
}, 30_000);

test("the end of a worker gives up its turn, and its session goes on in another thread", async () => {
  const own = await agent(["main"]).session();
  const worker = new Worker(program("worker"), { workerData: { stay: true, store } });
  const [{ id }] = await once(worker, "message");
  await worker.terminate();
  await goesOn(await resumed(agent(["one", "two"], "thread"), id));
  expect(await own.ask("go")).toBe("main");
}, 30_000);
