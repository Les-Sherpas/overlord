// `bun test` from this directory: the `card` tool against a fake `pi` that records what it registers, and an in-memory
// `fetch` standing for overlordd's `POST /api/verb` (records `ask card`'s stdin, answers or refuses as the test says).
import { afterEach, describe, expect, test as it } from "bun:test";
import process from "node:process";
import rules from "../crates/overlord-core/tests/fixtures/lead-rules.json" with { type: "json" };
import register from "./overlord-card.ts";

type Result = { content: { text: string }[]; isError?: boolean };
type Tool = {
  name: string;
  description: string;
  parameters: { properties: Record<string, unknown>; required: string[] };
  execute: (id: string, params: Record<string, unknown>) => Promise<Result>;
};

const saved = { ...process.env };
const realFetch = globalThis.fetch;

afterEach(() => {
  process.env = { ...saved };
  globalThis.fetch = realFetch;
});

/** overlordd as an in-memory `fetch`: `ask card` keeps its stdin in `raised`, then answers `{id}` or refuses. */
function fakeOverlordd(refusal?: string): { raised: unknown[] } {
  const raised: unknown[] = [];
  globalThis.fetch = (async (url: string | URL | Request, init?: RequestInit) => {
    expect(String(url)).toBe("http://overlordd.test/api/verb");
    const body = JSON.parse(String(init?.body)) as { argv: string[]; stdin?: string };
    expect(body.argv).toEqual(["ask", "card"]);
    raised.push(JSON.parse(Buffer.from(body.stdin ?? "", "base64").toString()));
    const stdout =
      refusal === undefined
        ? `${JSON.stringify({ card: {}, id: 3 })}\n`
        : `${JSON.stringify({ error: refusal })}\n`;
    return Response.json({ code: refusal === undefined ? 0 : 1, stderr: "", stdout });
  }) as typeof fetch;
  Object.assign(process.env, {
    OVERLORD_TOKEN: "ovl_a_fake",
    OVERLORD_URL: "http://overlordd.test",
  });
  return { raised };
}

function loaded(profile: string | undefined): { tools: Tool[]; commands: string[] } {
  for (const name of ["OVERLORD_SESSION", "OVERLORD_PROFILE", "OVERLORD_MAIN"]) {
    delete process.env[name];
  }
  if (profile !== undefined) {
    process.env["OVERLORD_SESSION"] = profile === "lead" ? "Lead" : "Ann";
    process.env["OVERLORD_PROFILE"] = profile;
    if (profile === "lead") process.env["OVERLORD_MAIN"] = "1";
  }
  const tools: Tool[] = [];
  const commands: string[] = [];
  // omp's typebox, as far as the extension uses it.
  const Type = {
    Array: (items: unknown, options: Record<string, unknown> = {}) => ({
      items,
      type: "array",
      ...options,
    }),
    Boolean: () => ({ type: "boolean" }),
    Object: (properties: Record<string, { optional?: boolean }>) => ({
      properties,
      required: Object.keys(properties).filter((k) => properties[k]?.optional !== true),
      type: "object",
    }),
    Optional: (schema: Record<string, unknown>) => ({ ...schema, optional: true }),
    String: (options: Record<string, unknown> = {}) => ({ type: "string", ...options }),
  };
  const pi = {
    registerCommand: (name: string) => commands.push(name),
    registerTool: (tool: Tool) => tools.push(tool),
    typebox: { Type },
  };
  register(pi as never);
  return { commands, tools };
}

const ASKING = {
  actions: [
    { default: true, id: "ship", label: "Ship it" },
    { id: "wait", label: "Wait" },
  ],
  body: "<p>Ready</p>",
  id: "tasks-panel",
  title: " Tasks panel v2 ",
};

describe("overlord-card", () => {
  it.each(["lead", "worker", "orchestrator"])(
    "%s gets `card` with {id?, title, body?, actions?} and the status command",
    (profile) => {
      const { commands, tools } = loaded(profile);
      expect(commands).toEqual(["overlord-card"]);
      expect(tools.map((t) => t.name)).toEqual(["card"]);
      expect(tools[0]?.parameters.required).toEqual(["title"]);
      expect(Object.keys(tools[0]?.parameters.properties ?? {}).sort()).toEqual([
        "actions",
        "body",
        "id",
        "title",
      ]);
      expect(tools[0]?.description.length).toBeLessThanOrEqual(2048);
    },
  );

  it("a session overlord did not start gets nothing", () => {
    expect(loaded(undefined)).toEqual({ commands: [], tools: [] });
  });

  it("the main session's card with buttons is kept through `ask card` and names the click's marker", async () => {
    const { raised } = fakeOverlordd();
    const out = await loaded("lead").tools[0]?.execute("toolu_1", ASKING);
    expect(raised).toEqual([{ args: ASKING, call: "toolu_1" }]);
    expect(out?.isError).toBeUndefined();
    expect(out?.content[0]?.text).toBe(
      "Card shown: Tasks panel v2 (tasks-panel). The user's click arrives as your next message opening with [ask toolu_1]; do not wait for it in this turn.",
    );
  });

  it("a display-only card is any session's and mentions no click, keyed by its call without an id", async () => {
    const { raised } = fakeOverlordd();
    const out = await loaded("worker").tools[0]?.execute("toolu_2", { title: "Report" });
    expect(raised).toEqual([{ args: { title: "Report" }, call: "toolu_2" }]);
    expect(out?.content[0]?.text).toBe("Card shown: Report (toolu_2).");
  });

  it("a worker's card with buttons is refused before reaching overlordd, naming the fix", async () => {
    const { raised } = fakeOverlordd();
    const out = await loaded("worker").tools[0]?.execute("toolu_3", ASKING);
    expect(raised).toEqual([]);
    expect(out?.isError).toBeTrue();
    expect(out?.content[0]?.text).toBe(
      "Not shown: only the main session asks Loup; mail your question to it, or raise the card without actions to only show it.",
    );
  });

  it("a card overlordd refuses is not shown, and says why", async () => {
    fakeOverlordd("Ann is no lead");
    const out = await loaded("lead").tools[0]?.execute("toolu_4", ASKING);
    expect(out?.isError).toBeTrue();
    expect(out?.content[0]?.text).toBe("Not shown: overlord ask card failed: Ann is no lead.");
  });

  // The rows the transcript (`session_files/action_card.rs`) and the web are tested with.
  it.each(rules.action_card)(
    "answers the row as the shared rule does",
    async ({ args, problem }) => {
      fakeOverlordd();
      const out = await loaded("lead").tools[0]?.execute("toolu_5", args);
      expect({ isError: out?.isError, text: out?.content[0]?.text }).toEqual(
        problem === null
          ? { isError: undefined, text: expect.stringContaining("Card shown: ") }
          : { isError: true, text: `Not shown: ${problem}.` },
      );
    },
  );
});
