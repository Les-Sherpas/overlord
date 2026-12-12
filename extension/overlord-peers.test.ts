// `bun test` from this directory: the extension against a fake `pi` that records what it registers.
import { afterEach, describe, expect, test as it } from "bun:test";
import process from "node:process";
import register, { holdBusySession } from "./overlord-peers.ts";

type Handler = (event: unknown, ctx: unknown) => unknown;

const saved = process.env["OVERLORD_SESSION"];

afterEach(() => {
  if (saved === undefined) delete process.env["OVERLORD_SESSION"];
  else process.env["OVERLORD_SESSION"] = saved;
});

/** What the extension registers in a session named `session` (none: a session overlord did not start). */
function loaded(session: string | undefined) {
  if (session === undefined) delete process.env["OVERLORD_SESSION"];
  else process.env["OVERLORD_SESSION"] = session;
  const commands: string[] = [];
  const handlers = new Map<string, Handler>();
  const named: string[] = [];
  let current: string | undefined;
  const pi = {
    getSessionName: () => current,
    on: (event: string, handler: Handler) => void handlers.set(event, handler),
    registerCommand: (name: string) => void commands.push(name),
    setSessionName: async (name: string) => {
      named.push(name);
      current = name;
    },
  };
  // The fake implements only what the extension calls.
  register(pi as never);
  const fire = (event: string, kind = "main") => handlers.get(event)?.({}, { agent: { kind } });
  /** omp's `new_session`: the name is cleared. */
  const clear = () => {
    current = undefined;
  };
  return { clear, commands, fire, handlers, named };
}

describe("overlord-peers", () => {
  it("names the session after OVERLORD_SESSION at start and after every switch", async () => {
    const { clear, commands, fire, named } = loaded("QuietWolf");
    expect(commands).toEqual(["overlord-peers"]);
    await fire("session_start");
    expect(named).toEqual(["QuietWolf"]);
    await fire("session_start");
    expect(named).toEqual(["QuietWolf"]);
    clear();
    await fire("session_switch");
    expect(named).toEqual(["QuietWolf", "QuietWolf"]);
  });

  it("never names a subagent's session", async () => {
    const { fire, named } = loaded("QuietWolf");
    await fire("session_start", "subagent");
    await fire("session_switch", "subagent");
    expect(named).toEqual([]);
  });

  it("registers nothing in a session overlord did not start", () => {
    const { commands, handlers } = loaded(undefined);
    expect(commands).toEqual([]);
    expect(handlers.size).toBe(0);
  });
});

describe("a session switch", () => {
  it("is refused mid-turn, so overlordd's new_session never aborts a running turn", () => {
    expect(holdBusySession({ isIdle: () => false })).toEqual({ cancel: true });
    expect(holdBusySession({ isIdle: () => true })).toBeUndefined();
  });

  it("is vetoed through session_before_switch", () => {
    const { handlers } = loaded("QuietWolf");
    const veto = handlers.get("session_before_switch");
    expect(veto?.({}, { isIdle: () => false })).toEqual({ cancel: true });
    expect(veto?.({}, { isIdle: () => true })).toBeUndefined();
  });
});
