// SPDX-License-Identifier: Apache-2.0

import { native, nativeAsync } from "./errors.js";
import type { Event, Outcome } from "./events.js";
import type { SarathiSession, SarathiTurn } from "./native.js";

/** Options of a turn. */
export interface RunOptions {
  /** Interrupts the turn when it aborts. The turn still ends with its `done` event. */
  signal?: AbortSignal;
}

/** A conversation with an agent, one turn at a time. */
export class Session {
  readonly #native: SarathiSession;

  /** @internal */
  constructor(session: SarathiSession) {
    this.#native = session;
  }

  /** The session's id, which names its log. */
  get id(): string {
    return native(() => this.#native.id());
  }

  /**
   * Starts a turn and gives its events. Leaving the loop early interrupts the turn, and so does losing the iterator:
   * read it to the end.
   *
   * @throws SessionBusyError while another turn runs
   * @throws the signal's reason if it has aborted already
   */
  run(text: string, options: RunOptions = {}): Turn {
    return start(options, () => this.#native.run(text));
  }

  /** Whether the resumed session ended in the middle of a turn. `run` and `ask` are refused until `finish`. */
  get unfinished(): boolean {
    return native(() => this.#native.unfinished());
  }

  /**
   * Goes on with the turn that was cut short, and gives its events like `run`.
   *
   * @throws SarathiError if no turn is unfinished
   * @throws SessionBusyError while another turn runs
   * @throws the signal's reason if it has aborted already
   */
  finish(options: RunOptions = {}): Turn {
    return start(options, () => this.#native.finish());
  }

  /**
   * Runs a turn and gives the model's last text.
   *
   * @throws TurnError if the turn does not finish; its `outcome` says how it ended
   */
  async ask(text: string, options: RunOptions = {}): Promise<string> {
    checkSignal(options.signal);
    const turn = native(() => this.#native.run(text));
    const detach = onAbort(turn, options.signal);
    try {
      return await nativeAsync(() => turn.answer());
    } finally {
      detach();
    }
  }

  /**
   * Adds a message to the running turn. The model reads it at its next call.
   *
   * @throws SarathiError if no turn runs
   */
  steer(text: string): void {
    native(() => this.#native.steer(text));
  }

  /** Asks the running turn to stop, if there is one. */
  interrupt(): void {
    native(() => this.#native.interrupt());
  }
}

/** The events of a turn. */
export class Turn implements AsyncIterableIterator<Event> {
  readonly #native: SarathiTurn;
  readonly #detach: () => void;
  #last: Promise<unknown> = Promise.resolve();
  #closed = false;

  /** @internal */
  constructor(turn: SarathiTurn, detach: () => void) {
    this.#native = turn;
    this.#detach = detach;
  }

  /**
   * How the turn ended, or `undefined` while it runs.
   *
   * @throws SarathiError, like `reply` and `unsent`, if the turn broke off with an error that `next` threw
   */
  get outcome(): Outcome | undefined {
    return this.#end()?.outcome;
  }

  /** The final text, or `undefined` while the turn runs or if it has none. */
  get reply(): string | undefined {
    return this.#end()?.reply ?? undefined;
  }

  /** The contents of the `steer` messages that the model did not see. */
  get unsent(): unknown[] {
    return this.#end()?.unsent ?? [];
  }

  /** The next event. Calls may overlap; they are answered in order. */
  next(): Promise<IteratorResult<Event, undefined>> {
    const next = this.#last.then(() => this.#read());
    this.#last = next.catch(() => {});
    return next;
  }

  /** Interrupts the turn and ends the iterator. The session can run its next turn. */
  async return(): Promise<IteratorResult<Event, undefined>> {
    if (!this.#closed) {
      this.#close();
      native(() => this.#native.close());
    }
    return { done: true, value: undefined };
  }

  [Symbol.asyncIterator](): this {
    return this;
  }

  #end(): { outcome: Outcome; reply: string | null; unsent: unknown[] } | undefined {
    const end = native(() => this.#native.end());
    return end === null ? undefined : JSON.parse(end);
  }

  async #read(): Promise<IteratorResult<Event, undefined>> {
    if (!this.#closed) {
      try {
        const event = await nativeAsync(() => this.#native.next());
        if (event !== null && !this.#closed) return { done: false, value: JSON.parse(event) };
      } catch (error) {
        // `return` came first: the turn was given up, which is no error of this call.
        if (this.#closed) return { done: true, value: undefined };
        this.#close();
        throw error;
      }
      this.#close();
    }
    return { done: true, value: undefined };
  }

  #close(): void {
    this.#closed = true;
    this.#detach();
  }
}

/** Throws before a turn starts if `signal` has aborted, or could not interrupt it. Another realm's signal is fine. */
function checkSignal(signal: AbortSignal | undefined): void {
  if (signal === undefined) return;
  if (typeof signal?.throwIfAborted !== "function" || typeof signal.addEventListener !== "function") {
    throw new TypeError("`signal` is not an AbortSignal");
  }
  signal.throwIfAborted();
}

function start({ signal }: RunOptions, begin: () => SarathiTurn): Turn {
  checkSignal(signal);
  const turn = native(begin);
  return new Turn(turn, onAbort(turn, signal));
}

/** Detaches the turns that were collected before they ended from their signals. */
const lost = new FinalizationRegistry<() => void>((detach) => detach());

/** Interrupts `turn` when `signal` aborts. The result ends that. A long-lived signal does not keep the turn alive. */
function onAbort(turn: SarathiTurn, signal: AbortSignal | undefined): () => void {
  if (signal === undefined) return () => {};
  const weak = new WeakRef(turn);
  const abort = () => {
    try {
      weak.deref()?.interrupt();
    } catch {
      // An error in a listener would end the process.
    }
  };
  const detach = () => signal.removeEventListener("abort", abort);
  signal.addEventListener("abort", abort, { once: true });
  lost.register(turn, detach);
  return detach;
}
