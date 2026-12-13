// `bun test` from this directory. The extension against a fake omp, its `overlord guard *` verbs an in-memory function
// and the `guard run-process` runner an in-memory child: the bash block, the status command, and `run_process`'s
// protocol with its runner (answer, updates, abort). The queue and the runner themselves are the Rust binary's tests.
import { afterEach, describe, expect, test as it, jest } from "bun:test";
import { resolve } from "node:path";
import process from "node:process";
import { type FakeChild, fakeChild, launching } from "./fake-child.ts";
import register from "./overlord-processes.ts";

type Handler = (event: { toolName: string; input: unknown }, ctx: unknown) => unknown;
type Result = { content: { type: string; text: string }[]; isError?: boolean };
type Params = {
  command: string;
  cwd?: string;
  timeout_s?: number;
  service?: boolean;
  port?: number;
};
type Tool = {
  execute: (
    id: string,
    params: Params,
    signal: AbortSignal | undefined,
    onUpdate: ((update: unknown) => void) | undefined,
    ctx: { cwd: string },
  ) => Promise<Result>;
};
type Notice = { message: string; level: string };
type Json = (verb: readonly string[], request: unknown) => Promise<Record<string, unknown>>;
type Loaded = {
  handler?: Handler;
  tool?: Tool;
  shutdown?: () => Promise<void>;
  commands: string[];
  status?: (
    args: string,
    ctx: { ui: { notify: (message: string, level: string) => void } },
  ) => Promise<void>;
};

const saved = { ...process.env };

afterEach(() => {
  process.env = { ...saved };
  jest.useRealTimers();
});

/** A fake omp's `pi`: the zod builder is a pass-through, since only the shape's presence matters here. */
function fakePi(loaded: Loaded): unknown {
  const z = {
    boolean: () => z,
    enum: () => z,
    number: () => z,
    object: () => z,
    optional: () => z,
    string: () => z,
  };
  return {
    on: (name: string, h: Handler) => {
      if (name === "tool_call") {
        loaded.handler = h;
      }
      if (name === "session_shutdown") {
        loaded.shutdown = async () => {
          await h({ input: null, toolName: "" }, {});
        };
      }
    },
    registerCommand: (name: string, command: { handler: NonNullable<Loaded["status"]> }) => {
      loaded.commands.push(name);
      loaded.status = command.handler;
    },
    registerTool: (tool: Tool) => {
      loaded.tool = tool;
    },
    zod: z,
  };
}

const SESSION = {
  OVERLORD_KEY: "/test/x",
  OVERLORD_PROFILE: "worker",
  OVERLORD_SESSION: "Ann",
};

/** Load the extension as a session with `env`, its verbs `json`, its runner `runner` (default: one that never starts). */
function load(env: Record<string, string>, json: Json, runner?: FakeChild): Loaded {
  process.env = { HOME: "/nonexistent", ...env };
  const loaded: Loaded = { commands: [] };
  const start = runner === undefined ? undefined : launching(runner).start;
  register(fakePi(loaded) as never, { json, ...(start === undefined ? {} : { start }) });
  return loaded;
}

/** The verbs of an overlordd whose queue is `on`: `launches` says yes to a command that mentions `bun test`. */
function verbs(on: boolean, calls: string[] = []): Json {
  return (verb, request) => {
    calls.push(verb.join(" "));
    switch (verb.join(" ")) {
      case "guard process-queueing":
        return Promise.resolve({ queueing: on });
      case "guard launches": {
        const { command } = request as { command: string };
        return Promise.resolve({ launches: command.includes("bun test"), state: command });
      }
      default:
        return Promise.resolve({});
    }
  };
}

const MAIN_CTX = { agent: { kind: "main" }, cwd: "/work" };
const block = (h: Handler | undefined, command: string, ctx: unknown = MAIN_CTX) =>
  h?.({ input: { command }, toolName: "bash" }, ctx);

describe("overlord-processes: the bash block", () => {
  it("a build is refused in an overlord session's root, with the queue on", async () => {
    const loaded = load(SESSION, verbs(true));
    expect(loaded.commands).toEqual(["overlord-processes"]);
    expect(await block(loaded.handler, "timeout 900 bun test ./test")).toMatchObject({
      block: true,
    });
    expect(await block(loaded.handler, "git status")).toBeUndefined();
  });

  it("hands `guard launches` the command, the cwd it runs in and the state its last reply gave", async () => {
    const asked: unknown[] = [];
    const loaded = load(SESSION, (verb, request) => {
      if (verb[1] === "launches") {
        asked.push(request);
      }
      return verbs(true)(verb, request);
    });
    await block(loaded.handler, "git status");
    await loaded.handler?.({ input: { command: "ls", cwd: "sub" }, toolName: "bash" }, MAIN_CTX);
    expect(asked).toEqual([
      { command: "git status", cwd: "/work", state: null },
      { command: "ls", cwd: resolve("/work", "sub"), state: "git status" },
    ]);
  });

  it("a subagent's bash, another tool, a call without a command, a queue off and a session no workspace started are left alone", async () => {
    const calls: string[] = [];
    const loaded = load(SESSION, verbs(true, calls));
    expect(
      await block(loaded.handler, "bun test", { agent: { kind: "sub" }, cwd: "/work" }),
    ).toBeUndefined();
    expect(
      await loaded.handler?.({ input: { command: "bun test" }, toolName: "eval" }, MAIN_CTX),
    ).toBeUndefined();
    expect(
      await loaded.handler?.({ input: { cwd: "/work" }, toolName: "bash" }, MAIN_CTX),
    ).toBeUndefined();
    expect(await loaded.handler?.({ input: null, toolName: "bash" }, MAIN_CTX)).toBeUndefined();
    expect(calls).toEqual([]);

    const off: string[] = [];
    const idle = load(SESSION, verbs(false, off));
    expect(await block(idle.handler, "bun test")).toBeUndefined();
    expect(off).toEqual(["guard process-queueing"]);

    const none = load({}, verbs(true));
    expect(none.handler).toBeUndefined();
    expect(none.tool).toBeUndefined();
  });

  it("the main session gets no run_process, and its bash is not sent to one", () => {
    const loaded = load({ ...SESSION, OVERLORD_MAIN: "1", OVERLORD_PROFILE: "lead" }, verbs(true));
    expect(loaded.commands).toEqual(["overlord-processes"]);
    expect(loaded.tool).toBeUndefined();
    expect(loaded.handler).toBeUndefined();
  });

  it("a failing check leaves bash alone and warns once per failure", async () => {
    let failure: string | null = "boom";
    const loaded = load(SESSION, () =>
      failure === null ? Promise.resolve({ queueing: false }) : Promise.reject(new Error(failure)),
    );
    const said: Notice[] = [];
    const ctx = {
      agent: { kind: "main" },
      cwd: "/work",
      ui: { notify: (message: string, level: string) => said.push({ level, message }) },
    };
    expect(await block(loaded.handler, "bun test", ctx)).toBeUndefined();
    expect(await block(loaded.handler, "bun test", ctx)).toBeUndefined();
    failure = null;
    expect(await block(loaded.handler, "bun test", ctx)).toBeUndefined();
    failure = "boom";
    await block(loaded.handler, "bun test", ctx);
    expect(said).toEqual([
      { level: "warning", message: "overlord-processes: boom; bash is not sent to run_process" },
      { level: "warning", message: "overlord-processes: boom; bash is not sent to run_process" },
    ]);
  });

  it("two bash gates fired together run one after the other: the second sees the first's state", async () => {
    const states: unknown[] = [];
    const loaded = load(SESSION, async (verb, request) => {
      if (verb[1] === "process-queueing") {
        return { queueing: true };
      }
      states.push((request as { state: unknown }).state);
      await Bun.sleep(20);
      return { launches: false, state: states.length };
    });
    await Promise.all([block(loaded.handler, "ls"), block(loaded.handler, "pwd")]);
    expect(states).toEqual([null, 1]);
  });
});

describe("overlord-processes: the status command", () => {
  /** What `/overlord-processes` tells the user. */
  async function status(loaded: Loaded): Promise<Notice[]> {
    const notices: Notice[] = [];
    await loaded.status?.("", {
      ui: { notify: (message, level) => void notices.push({ level, message }) },
    });
    return notices;
  }

  it("says whether overlordd's queue is on", async () => {
    expect(await status(load(SESSION, verbs(false)))).toEqual([
      { level: "info", message: "overlord-processes: Ann, overlordd's queue off" },
    ]);
    expect(await status(load(SESSION, verbs(true)))).toEqual([
      { level: "info", message: "overlord-processes: Ann, overlordd's queue on" },
    ]);
  });

  it("reports a failing check as a warning, never as the queue being off", async () => {
    const loaded = load(SESSION, () => Promise.reject(new Error("could not run")));
    expect(await status(loaded)).toEqual([
      { level: "warning", message: "overlord-processes: Ann, queue check failed (could not run)" },
    ]);
    const odd = load(SESSION, () => Promise.reject("odd"));
    expect((await status(odd))[0]?.message).toBe(
      "overlord-processes: Ann, queue check failed (odd)",
    );
  });
});

describe("overlord-processes: run_process", () => {
  const RunCtx = { cwd: "/work" };

  /** A loaded session, its runner the returned in-memory child. */
  function session(env: Record<string, string> = SESSION) {
    const runner = fakeChild();
    const starts = launching(runner);
    process.env = { HOME: "/nonexistent", OVERLORD_EXE: "/opt/overlord", ...env };
    const loaded: Loaded = { commands: [] };
    register(fakePi(loaded) as never, { json: verbs(true), start: starts.start });
    if (loaded.tool === undefined) {
      throw new Error("no run_process registered");
    }
    const tool = loaded.tool;
    return {
      loaded,
      runner,
      starts,
      run: (
        params: Params,
        signal?: AbortSignal,
        onUpdate?: (update: unknown) => void,
      ): Promise<Result> => tool.execute("t1", params, signal, onUpdate, RunCtx),
    };
  }

  it("starts `overlord guard run-process` in the command's cwd, hands it the request, and returns its answer", async () => {
    const { run, runner, starts } = session();
    const out = run({
      command: "bun test",
      cwd: "sub",
      port: 3000,
      service: true,
      timeout_s: 60,
    });
    runner.say('{"text": "hello\\nexit code: 0", "is_error": false}\n');
    runner.close(0);
    expect(await out).toEqual({
      content: [{ text: "hello\nexit code: 0", type: "text" }],
      isError: false,
    });
    expect(starts.started).toEqual([
      { args: ["guard", "run-process"], cwd: resolve("/work", "sub"), program: "/opt/overlord" },
    ]);
    expect(JSON.parse(runner.stdin())).toEqual({
      command: "bun test",
      cwd: resolve("/work", "sub"),
      id: expect.stringMatching(/\.r1$/u),
      port: 3000,
      service: true,
      timeout_s: 60,
    });
  });

  it("a request without optional fields names only the command, the session's cwd and its id", async () => {
    const { run, runner } = session();
    const out = run({ command: "true" });
    runner.say('{"text": "oops\\nexit code: 1", "is_error": true}');
    runner.close(0);
    expect((await out).isError).toBeTrue();
    expect(Object.keys(JSON.parse(runner.stdin())).sort()).toEqual(["command", "cwd", "id"]);
    expect(JSON.parse(runner.stdin()).cwd).toBe("/work");
  });

  it("reports each tail update as it arrives, across chunks, and sets aside lines that are no JSON", async () => {
    const { run, runner } = session();
    const updates: unknown[] = [];
    const out = run({ command: "make" }, undefined, (u) => updates.push(u));
    runner.say('{"update": "line 1"}\n{"upda');
    runner.say('te": "line 2"}\nnot json\n\n7\n');
    runner.say('{"text": "done", "is_error": false}\n');
    runner.close(0);
    expect((await out).content[0]?.text).toBe("done");
    expect(updates).toEqual([
      { content: [{ text: "line 1", type: "text" }] },
      { content: [{ text: "line 2", type: "text" }] },
    ]);
  });

  it("an answer without a trailing newline still counts", async () => {
    const { run, runner } = session();
    const out = run({ command: "make" });
    runner.say('{"text": "tail", "is_error": false}');
    runner.close(0);
    expect((await out).content[0]?.text).toBe("tail");
  });

  it("a runner that dies without answering fails the call with its stderr, else its exit status", async () => {
    const quiet = session();
    const first = quiet.run({ command: "make" });
    quiet.runner.close(2);
    await expect(first).rejects.toThrow("overlord guard run-process failed (exit 2)");

    const loud = session();
    const second = loud.run({ command: "make" });
    loud.runner.say("garbage\n");
    loud.runner.complain("  no room ");
    loud.runner.close(1);
    await expect(second).rejects.toThrow("overlord guard run-process failed (garbage\n  no room)");

    const stopped = session();
    const third = stopped.run({ command: "make" });
    stopped.runner.close(null, "SIGSEGV");
    await expect(third).rejects.toThrow("overlord guard run-process failed (exit SIGSEGV)");
  });

  it("a runner that cannot start fails the call", async () => {
    const { run, runner } = session();
    const out = run({ command: "make" });
    runner.fail(new Error("spawn ENOENT"));
    await expect(out).rejects.toThrow("overlord guard run-process could not run: spawn ENOENT");
  });

  it("aborted before it starts: cancelled, no runner started", async () => {
    const { run, starts } = session();
    const abort = new AbortController();
    abort.abort();
    const out = await run({ command: "true" }, abort.signal);
    expect(out).toEqual({
      content: [{ text: "cancelled before admission", type: "text" }],
      isError: true,
    });
    expect(starts.started).toEqual([]);
  });

  it("aborted while queued: the runner gets SIGTERM, and its exit by that signal is a cancellation", async () => {
    const { run, runner } = session();
    const abort = new AbortController();
    const out = run({ command: "true" }, abort.signal);
    abort.abort();
    expect(runner.kills).toEqual(["SIGTERM"]);
    runner.close(null, "SIGTERM");
    expect(await out).toEqual({
      content: [{ text: "cancelled before admission", type: "text" }],
      isError: true,
    });
  });

  it("aborted, the runner still answers: its answer stands", async () => {
    const { run, runner } = session();
    const abort = new AbortController();
    const out = run({ command: "sleep 9" }, abort.signal);
    abort.abort();
    runner.say('{"text": "exit code: 143", "is_error": true}\n');
    runner.close(0);
    expect((await out).content[0]?.text).toBe("exit code: 143");
  });

  it("an abort the runner ignores is killed after the grace: cancelled", async () => {
    jest.useFakeTimers();
    const { run, runner } = session();
    const abort = new AbortController();
    const out = run({ command: "true" }, abort.signal);
    abort.abort();
    expect(runner.kills).toEqual(["SIGTERM"]);
    jest.advanceTimersByTime(4999);
    expect(runner.kills).toEqual(["SIGTERM"]);
    jest.advanceTimersByTime(1);
    expect(runner.kills).toEqual(["SIGTERM", "SIGKILL"]);
    expect((await out).isError).toBeTrue();
  });
});

describe("overlord-processes: the session ending", () => {
  it("cancels what is still queued or running, and every service, and survives a cancel that fails", async () => {
    const cancelled: unknown[] = [];
    const runner = fakeChild();
    process.env = { HOME: "/nonexistent", ...SESSION };
    const loaded: Loaded = { commands: [] };
    register(fakePi(loaded) as never, {
      json: (verb, request) => {
        if (verb[1] === "process-cancel") {
          cancelled.push((request as { id: string }).id);
          return Promise.reject(new Error("gone"));
        }
        return verbs(true)(verb, request);
      },
      start: launching(runner).start,
    });
    const tool = loaded.tool;
    if (tool === undefined) {
      throw new Error("no run_process registered");
    }
    const ctx = { cwd: "/work" };
    void tool.execute("a", { command: "make" }, undefined, undefined, ctx);
    void tool.execute("b", { command: "serve", service: true }, undefined, undefined, ctx);
    await loaded.shutdown?.();
    expect((cancelled as string[]).map((id) => id.replace(/^.*\./u, "")).sort()).toEqual([
      "r1",
      "r2",
      "r2",
    ]);
  });
});
