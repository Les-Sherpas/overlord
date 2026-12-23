// `bun test` from this directory. The extension against a fake omp, its `overlord guard check` an in-memory function:
// what the extension relays of the checker's replies, and what it does alone when the checker cannot answer. The
// guard's rules themselves are the Rust binary's tests.
import { afterEach, describe, expect, test as it } from "bun:test";
import { join } from "node:path";
import process from "node:process";
import { type Verb } from "./lib/overlord.ts";
import register from "./overlord-merge-guard.ts";

type Event = { toolName: string; input: unknown; toolCallId?: string };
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

/** Every handler the extension registered, by event name. */
const registered = new Map<string, Handler>();

/** Load the extension as the session `env` names, its checker `check`. */
function load(env: Record<string, string>, check: Check, verb: Verb | null = null): Loaded {
  process.env = { HOME: "/nonexistent", ...env };
  const loaded: Loaded = { commands: [], handler: undefined, status: undefined };
  registered.clear();
  register(
    {
      on: (name: string, h: Handler) => {
        registered.set(name, h);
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
    verb,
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
function handlerOf(env: Record<string, string>, check: Check, verb: Verb | null = null): Handler {
  const { handler } = load(env, check, verb);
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

  it("records a refusal once as `subject block-rule`, with its rule, its call and its reason, and a pass records nothing", async () => {
    const posted: { argv: readonly string[]; stdin: unknown }[] = [];
    const verb: Verb = (argv, stdin) => {
      posted.push({ argv, stdin });
      return Promise.resolve({});
    };
    const replies: Record<string, unknown>[] = [
      { block: false },
      { block: true, call: "gh pr merge 5", reason: "refused", rule: "gh-pr-merge" },
    ];
    const handler = handlerOf(WORKER, () => Promise.resolve(replies.shift() ?? {}), verb);
    const { ctx } = notices();
    await handler(bash("gh pr view 5"), ctx);
    expect(posted).toEqual([]);
    expect(await handler(bash("gh pr merge 5"), ctx)).toEqual({ block: true, reason: "refused" });
    expect(posted).toEqual([
      {
        argv: ["subject", "block-rule"],
        stdin: JSON.stringify({ call: "gh pr merge 5", reason: "refused", rule: "gh-pr-merge" }),
      },
    ]);
  });

  describe("the refusal card ends once the session moves on", () => {
    const refusing = { block: true, call: "bash x.sh", reason: "refused", rule: "opaque-script" };
    const setup = (replies: Record<string, unknown>[]) => {
      const argvs: string[] = [];
      const verb: Verb = (argv) => {
        argvs.push(argv.join(" "));
        return Promise.resolve({});
      };
      const gate = handlerOf(WORKER, () => Promise.resolve(replies.shift() ?? {}), verb);
      const on = (name: string): Handler => {
        const h = registered.get(name);
        if (!h) throw new Error(`no ${name} handler registered`);
        return h;
      };
      const call = (id: string): Event => ({ ...bash(id), toolCallId: id });
      const result = (id: string, isError: boolean) => ({
        content: [],
        input: {},
        isError,
        toolCallId: id,
        toolName: "bash",
      });
      return { argvs, call, gate, on, result };
    };

    it("a later call the gate passed that succeeds clears it; a failing one or the refused one does not", async () => {
      const { argvs, call, gate, on, result } = setup([
        refusing,
        { block: false },
        { block: false },
      ]);
      const { ctx } = notices();
      await gate(call("refused"), ctx);
      await on("tool_result")(result("refused", true) as never, ctx);
      await gate(call("fails"), ctx);
      await gate(call("passes"), ctx);
      await on("tool_result")(result("fails", true) as never, ctx);
      expect(argvs).toEqual(["subject block-rule"]);
      await on("tool_result")(result("passes", false) as never, ctx);
      expect(argvs).toEqual(["subject block-rule", "subject clear-rule"]);
      await on("tool_result")(result("passes", false) as never, ctx);
      expect(argvs).toEqual(["subject block-rule", "subject clear-rule"]);
    });

    it("a failed clear is said and retried at the next turn end", async () => {
      let failing = true;
      const argvs: string[] = [];
      const verb: Verb = (argv) => {
        argvs.push(argv.join(" "));
        return argv[1] === "clear-rule" && failing
          ? Promise.reject(new Error("overlordd down"))
          : Promise.resolve({});
      };
      handlerOf(WORKER, () => Promise.resolve(refusing), verb);
      const gate = registered.get("tool_call") as Handler;
      const end = registered.get("agent_end") as Handler;
      const { ctx, said } = notices();
      await gate(bash("x"), ctx);
      await end({} as never, ctx);
      expect(said.map((s) => s.text).join("\n")).toContain("not cleared (overlordd down)");
      failing = false;
      await end({} as never, ctx);
      expect(argvs.filter((a) => a === "subject clear-rule")).toHaveLength(2);
    });
  });

  it("still refuses the call when recording the refusal fails, and says so", async () => {
    const verb: Verb = () => Promise.reject(new Error("overlordd down"));
    const handler = handlerOf(
      WORKER,
      () => Promise.resolve({ block: true, call: "c", reason: "refused", rule: "r" }),
      verb,
    );
    const { ctx, said } = notices();
    expect(await handler(bash("x"), ctx)).toEqual({ block: true, reason: "refused" });
    expect(said[0]?.text).toContain("not recorded (overlordd down)");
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
  own: string;
  unavailable_heading: string;
  unavailable_own: string;
  cases: { tool: string; input: unknown; matched: string | null; worker?: string }[];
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

  it("refuses a plain merge to every session in the binary's words and lets the rest run", async () => {
    const v = await vectors();
    for (const main of [false, true]) {
      const { handler } = failing(main, "overlord guard check failed (boom)");
      for (const c of v.cases) {
        const want =
          c.matched !== null
            ? { block: true, reason: [v.heading, v.own].join("\n") }
            : !main && c.worker !== undefined
              ? { block: true, reason: [v.unavailable_heading, v.unavailable_own].join("\n") }
              : undefined;
        expect({ case: c, main, got: await handler(c.tool, c.input) }).toEqual({
          case: c,
          main,
          got: want,
        });
      }
    }
    expect(v.cases.some((c) => c.matched !== null)).toBeTrue();
    expect(v.cases.some((c) => c.matched === null)).toBeTrue();
  });

  it("refuses direct access to private launch state when the checker cannot answer", async () => {
    const { handler } = failing(true, "synthetic checker outage");
    process.env["OVERLORD_STATE_DIR"] = "/state";
    const refusal = { block: true, reason: expect.stringContaining("/sessions/<name>/status") };
    const unavailable = { block: true, reason: expect.stringContaining("checker is unavailable") };
    expect(
      await handler("bash", { command: "jq '.sessions | keys' /state/session-host.json" }),
    ).toEqual(unavailable);
    expect(await handler("run_process", { command: "jq '.' notes.json" })).toEqual(unavailable);
    expect(
      await handler("bash", { command: "rg --glob '*.rs' -F /state/session-host.json crates" }),
    ).toBeUndefined();
    expect(
      await handler("eval", { code: `print("open('/state/session-host.json')")` }),
    ).toBeUndefined();
    expect(
      await handler("grep", { path: "/work", pattern: "/state/session-host.json" }),
    ).toBeUndefined();
    expect(await handler("read", { path: "/state/session-host.json.tmp" })).toEqual(refusal);
    expect(await handler("read", { path: "/work/session_host.rs" })).toBeUndefined();
    expect(
      await handler("bash", { command: "git grep -F session-host.json -- crates" }),
    ).toBeUndefined();
  });

  it("uses the default restore directory when the state override is empty", async () => {
    const { handler } = failing(true, "synthetic checker outage");
    process.env["OVERLORD_STATE_DIR"] = "";
    expect(
      await handler("read", { path: "/nonexistent/.local/state/overlord/session-host.json" }),
    ).toEqual({ block: true, reason: expect.stringContaining("/sessions/<name>/status") });
    expect(await handler("read", { path: "session-host.json" })).toBeUndefined();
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
