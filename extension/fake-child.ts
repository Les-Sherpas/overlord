// An in-memory child process for the tests: what a `Launch` returns instead of starting a program. The test plays the
// program's side: `say`/`complain` write its stdout/stderr, `close`/`fail` end it, `kills` records the signals it got.
import { EventEmitter } from "node:events";
import type { Child, Launch } from "./lib/overlord.ts";

export type FakeChild = {
  child: Child;
  /** What the extension wrote to the program's stdin. */
  stdin: () => string;
  kills: string[];
  say: (text: string) => void;
  complain: (text: string) => void;
  close: (code: number | null, signal?: string | null) => void;
  fail: (error: Error) => void;
};

export function fakeChild(): FakeChild {
  const child = new EventEmitter();
  const stdout = Object.assign(new EventEmitter(), { setEncoding: () => undefined });
  const stderr = Object.assign(new EventEmitter(), { setEncoding: () => undefined });
  let written = "";
  const stdin = Object.assign(new EventEmitter(), {
    end: (text: string) => {
      written += text;
    },
  });
  const kills: string[] = [];
  Object.assign(child, {
    kill: (signal: string) => {
      kills.push(signal);
      return true;
    },
    stderr,
    stdin,
    stdout,
  });
  return {
    child: child as unknown as Child,
    close: (code, signal = null) => child.emit("close", code, signal),
    complain: (text) => stderr.emit("data", text),
    fail: (error) => child.emit("error", error),
    kills,
    say: (text) => stdout.emit("data", text),
    stdin: () => written,
  };
}

/** A `Launch` that hands out `child` and records how it was asked for. */
export function launching(child: FakeChild): {
  start: Launch;
  started: { program: string; args: readonly string[]; cwd: string | undefined }[];
} {
  const started: { program: string; args: readonly string[]; cwd: string | undefined }[] = [];
  return {
    start: (program, args, cwd) => {
      started.push({ args, cwd, program });
      return child.child;
    },
    started,
  };
}
