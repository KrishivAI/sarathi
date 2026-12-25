// SPDX-License-Identifier: Apache-2.0

/** Answers one call of the native half, and never rejects. An input of `null` stops the call instead. */
export type NativeFunction = (call: number, input: string | null) => Promise<string>;

export interface SarathiTurn {
  next(): Promise<string | null>;
  answer(): Promise<string>;
  end(): string | null;
  interrupt(): void;
  close(): void;
}

export interface SarathiSession {
  id(): string;
  run(text: string): SarathiTurn;
  unfinished(): boolean;
  finish(): SarathiTurn;
  steer(text: string): void;
  interrupt(): void;
}

export interface SarathiAgent {
  /** With `stored`, an id, goes on with that session. */
  start(tools: NativeFunction[], permissions?: NativeFunction, stored?: string): Promise<SarathiSession>;
}

/** The part of a host's addon that belongs to Sarathi. */
export interface Addon {
  SarathiAgent: new (options: string) => SarathiAgent;
}

let load: (() => Addon) | undefined;
let loaded: Addon | undefined;

/** For the package that ships the addon: gives the function that loads it, called when the first agent is made. */
export function setAddon(loader: () => Addon): void {
  load = loader;
  loaded = undefined;
}

/** @internal */
export function addon(): Addon {
  if (loaded === undefined) {
    if (load === undefined) throw new Error("sarathi has no addon: its host did not call `setAddon`");
    loaded = load();
  }
  return loaded;
}
