// `bun test` from this directory. The extension against a fake omp, its `overlord guard check` an in-memory function:
// what the extension relays of the checker's replies, and what it does alone when the checker cannot answer. The
// guard's rules themselves are the Rust binary's tests.
import { afterEach, describe, expect, test as it } from "bun:test";
import { join } from "node:path";
import process from "node:process";
import register from "./overlord-merge-guard.ts";

type Event = { toolName: string; input: unknown };
type Handler = (event: Event, ctx: unknown) => Promise<unknown>;
type Check = (verb: readonly string[], request: unknown) => Promise<Record<string, unknown>>;

const saved = { ...process.env };

afterEach(() => {
  process.env = { ...saved };
});

type Loaded = {
  handler: Handler | undefined;
  commands: string[];
  status: ((args: string, ctx: unknown) => Promise<void>) | undefined;
};

/** Load the extension as the session `env` names, its checker `check`. */
function load(env: Record<string, string>, check: Check): Loaded {
  process.env = { HOME: "/nonexistent", ...env };
  const loaded: Loaded = { commands: [], handler: undefined, status: undefined };
  register(
    {
      on: (name: string, h: Handler) => {
        if (name === "tool_call") {
          loaded.handler = h;
        }
      },
      registerCommand: (name: string, command: { handler: Loaded["status"] }) => {
        loaded.commands.push(name);
        loaded.status = command.handler;
      },
    } as never,
    check,
  );
  return loaded;
}

const WORKER = { OVERLORD_KEY: "/test/x", OVERLORD_PROFILE: "worker", OVERLORD_SESSION: "Ann" };
const MAIN = { OVERLORD_KEY: "/test/x", OVERLORD_MAIN: "1", OVERLORD_PROFILE: "lead" };

const notices = () => {
  const said: { text: string; level: string }[] = [];
  return {
    ctx: {
      cwd: "/work",
      ui: { notify: (text: string, level: string) => said.push({ level, text }) },
    },
    said,
  };
};

/** The handler a session of `env` registered; its tests fail when it registered none. */
function handlerOf(env: Record<string, string>, check: Check): Handler {
  const { handler } = load(env, check);
  if (!handler) {
    throw new Error("no tool_call handler registered");
  }
  return handler;
}

const bash = (command: string): Event => ({ input: { command }, toolName: "bash" });

describe("overlord-merge-guard", () => {
  it("registers nothing in a session no workspace started, a herdr pane's included", () => {
    const unchecked: Check = () => Promise.reject(new Error("never asked"));
    expect(load({}, unchecked)).toEqual({ commands: [], handler: undefined, status: undefined });
    expect(load({ HERDR_PANE_ID: "w9:p1" }, unchecked).handler).toBeUndefined();
  });

  it("registers its status command, which says which identity it guards", async () => {
    const loaded = load(WORKER, () => Promise.resolve({}));
    expect(loaded.commands).toEqual(["overlord-merge-guard"]);
    const { ctx, said } = notices();
    await loaded.status?.("", { ui: ctx.ui });
    expect(said).toEqual([
      { level: "info", text: "overlord-merge-guard: Ann (worker) in /test/x" },
    ]);
    const main = notices();
    await load(MAIN, () => Promise.resolve({})).status?.("", { ui: main.ctx.ui });
    expect(main.said[0]?.text).toBe("overlord-merge-guard: ? (main) in /test/x");
  });

  it("asks the checker about every call with the tool, its input, the cwd and the last state, and relays its verdict", async () => {
    const asked: unknown[] = [];
    const replies: Record<string, unknown>[] = [
      { block: false, state: { n: 1 } },
      { block: true, notify: "guard note", reason: "refused: gh-pr-merge", state: { n: 2 } },
      { state: { n: 3 } },
    ];
    const handler = handlerOf(WORKER, (verb, request) => {
      asked.push({ request, verb });
      return Promise.resolve(replies.shift() ?? {});
    });
    const { ctx, said } = notices();
    expect(await handler(bash("gh pr view 5"), ctx)).toBeUndefined();
    expect(await handler(bash("gh pr merge 5"), ctx)).toEqual({
      block: true,
      reason: "refused: gh-pr-merge",
    });
    expect(await handler({ input: { code: "1" }, toolName: "eval" }, ctx)).toBeUndefined();
    expect(asked).toEqual([
      {
        request: { cwd: "/work", input: { command: "gh pr view 5" }, state: null, tool: "bash" },
        verb: ["guard", "check"],
      },
      {
        request: {
          cwd: "/work",
          input: { command: "gh pr merge 5" },
          state: { n: 1 },
          tool: "bash",
        },
        verb: ["guard", "check"],
      },
      {
        request: { cwd: "/work", input: { code: "1" }, state: { n: 2 }, tool: "eval" },
        verb: ["guard", "check"],
      },
    ]);
    expect(said).toEqual([{ level: "warning", text: "guard note" }]);
  });

  it("two gates fired together run one after the other: the second sees the first's state", async () => {
    const states: unknown[] = [];
    let calls = 0;
    const handler = handlerOf(WORKER, async (_verb, request) => {
      states.push((request as { state: unknown }).state);
      calls += 1;
      const n = calls;
      await Bun.sleep(20);
      return { block: false, state: n };
    });
    const { ctx } = notices();
    await Promise.all([handler(bash("ls"), ctx), handler(bash("pwd"), ctx)]);
    expect(states).toEqual([null, 1]);
  });
});

type Vectors = {
  heading: string;
  own: { session: string; main: string };
  cases: { tool: string; input: unknown; matched: string | null }[];
};

function vectors(): Promise<Vectors> {
  return Bun.file(
    join(import.meta.dir, "../crates/overlord/tests/fixtures/guard_fallback_vectors.json"),
  ).json();
}

describe("overlord-merge-guard when `overlord guard check` cannot answer", () => {
  const failsWith =
    (failure: string): Check =>
    () =>
      Promise.reject(new Error(failure));

  /** A handler whose checker fails with `failure`. */
  function failing(main: boolean, failure: string) {
    const handler = handlerOf(main ? MAIN : WORKER, failsWith(failure));
    const { ctx } = notices();
    return { handler: (tool: string, input: unknown) => handler({ input, toolName: tool }, ctx) };
  }

  it("refuses a session's plain merge in the binary's words and lets the rest run", async () => {
    const v = await vectors();
    const { handler } = failing(false, "overlord guard check failed (boom)");
    const own =
      "Overlord's merge guard could not check this command, so no merge passes; run the merge procedure from your system prompt (`merge_order`, `merge_attach`, `merge_update` with `ready: true`, then wait for the call notice) and retry once the guard answers.";
    for (const c of v.cases) {
      const want =
        c.matched === null ? undefined : { block: true, reason: [v.heading, own].join("\n") };
      expect({ case: c, got: await handler(c.tool, c.input) }).toEqual({ case: c, got: want });
    }
    expect(v.cases.some((c) => c.matched !== null)).toBeTrue();
    expect(v.cases.some((c) => c.matched === null)).toBeTrue();
  });

  it("tells the main session it never merges", async () => {
    const v = await vectors();
    const { handler } = failing(true, "boom");
    expect(await handler("bash", { command: "gh pr merge 5" })).toEqual({
      block: true,
      reason: [v.heading, v.own.main].join("\n"),
    });
  });

  it("warns once per failure, not once per call, and again after the checker has answered in between", async () => {
    let failure: string | null = "boom";
    const handler = handlerOf(WORKER, () =>
      failure === null ? Promise.resolve({ state: null }) : Promise.reject(new Error(failure)),
    );
    const { ctx, said } = notices();
    const call = (command: string) => handler(bash(command), ctx);
    await call("ls");
    await call("gh pr merge 5");
    await handler({ input: { code: "x = 1" }, toolName: "eval" }, ctx);
    failure = null;
    await call("ls");
    failure = "boom";
    await call("ls");
    expect(said.map((s) => s.text)).toEqual([
      "overlord-merge-guard: checker failed (boom); plain-text check only",
      "overlord-merge-guard: checker failed (boom); plain-text check only",
    ]);
  });

  it("reads a non-Error rejection as its text, and a call without a command field as no merge", async () => {
    const handler = handlerOf(WORKER, () => Promise.reject("odd"));
    const { ctx, said } = notices();
    expect(await handler({ input: null, toolName: "bash" }, ctx)).toBeUndefined();
    expect(await handler({ input: { command: 3 }, toolName: "bash" }, ctx)).toBeUndefined();
    expect(
      await handler({ input: { command: "gh pr merge 5" }, toolName: "mcp" }, ctx),
    ).toBeUndefined();
    expect(said[0]?.text).toBe("overlord-merge-guard: checker failed (odd); plain-text check only");
  });
});
