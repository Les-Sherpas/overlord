// `bun test` from this directory: the extension against a fake `pi` that records what it registers, and an in-memory
// `fetch` standing for overlordd's `POST /api/verb` (records the verb's stdin, answers or refuses as the test says).
import { afterEach, describe, expect, test as it } from "bun:test";
import process from "node:process";
import rules from "../crates/overlord-core/tests/fixtures/lead-rules.json" with { type: "json" };
import register from "./overlord-ask.ts";

type Result = { content: { text: string }[]; isError?: boolean };
type Tool = {
  name: string;
  parameters: unknown;
  execute: (id: string, params: { html: string; urgent?: string }) => Promise<Result>;
};

const saved = { ...process.env };
const realFetch = globalThis.fetch;

afterEach(() => {
  process.env = { ...saved };
  globalThis.fetch = realFetch;
});

/**
 * overlordd as an in-memory `fetch` the session's env names: `POST /api/verb` with the token, answered `{code, stdout,
 * stderr}` (`client.rs`). `ask raise` keeps its stdin in `raised`, then answers `answer`, or refuses when it is an Error.
 */
function fakeOverlordd(answer: unknown): { raised: (string | undefined)[] } {
  const raised: (string | undefined)[] = [];
  globalThis.fetch = (async (url: string | URL | Request, init?: RequestInit) => {
    expect(String(url)).toBe("http://overlordd.test/api/verb");
    expect(new Headers(init?.headers).get("authorization")).toBe("Bearer ovl_a_fake");
    const body = JSON.parse(String(init?.body)) as { argv: string[]; stdin?: string };
    if (body.argv.join(" ") !== "ask raise") {
      return Response.json({ code: 1, stderr: "", stdout: '{"error": "not served"}\n' });
    }
    raised.push(
      body.stdin === undefined ? undefined : Buffer.from(body.stdin, "base64").toString(),
    );
    if (answer instanceof Error) {
      const stdout = `${JSON.stringify({ error: answer.message })}\n`;
      return Response.json({ code: 1, stderr: "", stdout });
    }
    return Response.json({ code: 0, stderr: "", stdout: `${JSON.stringify(answer)}\n` });
  }) as typeof fetch;
  Object.assign(process.env, {
    OVERLORD_TOKEN: "ovl_a_fake",
    OVERLORD_URL: "http://overlordd.test",
  });
  return { raised };
}

/** The env of a session of `profile` (`lead` is the main session's; none: a session overlord did not start). */
const IDENTITY = ["OVERLORD_SESSION", "OVERLORD_PROFILE", "OVERLORD_MAIN"] as const;

function setSession(profile: string | undefined): void {
  for (const name of IDENTITY) delete process.env[name];
  if (profile === undefined) return;
  process.env["OVERLORD_SESSION"] = profile === "lead" ? "Lead" : "Ann";
  process.env["OVERLORD_PROFILE"] = profile;
  if (profile === "lead") process.env["OVERLORD_MAIN"] = "1";
}

/** What the extension registers in a session of `profile` (none: a session overlord did not start). */
function loaded(profile: string | undefined): { tools: Tool[]; commands: string[] } {
  setSession(profile);
  const tools: Tool[] = [];
  const commands: string[] = [];
  // omp's typebox, as far as the extension uses it: an object of strings, some optional.
  const Type = {
    Object: (properties: Record<string, { optional?: boolean }>) => ({
      properties,
      required: Object.keys(properties).filter((name) => properties[name]?.optional !== true),
      type: "object",
    }),
    Optional: (schema: Record<string, unknown>) => ({ ...schema, optional: true }),
    String: (options: Record<string, unknown>) => ({ type: "string", ...options }),
  };
  const pi = {
    registerCommand: (name: string) => commands.push(name),
    registerTool: (tool: Tool) => tools.push(tool),
    typebox: { Type },
  };
  // The fake implements only what the extension calls.
  register(pi as never);
  return { commands, tools };
}

const YES_NO =
  '<form><p>Ship it now?</p><label><input type="radio" name="go" value="yes" checked> Yes</label><label><input type="radio" name="go" value="no"> No</label></form>';

describe("overlord-ask", () => {
  it("the main session gets `ask`, shadowing omp's, with its {html} input and an optional urgent, and the status command", () => {
    const { commands, tools } = loaded("lead");
    expect(commands).toEqual(["overlord-ask"]);
    expect(tools.map((t) => t.name)).toEqual(["ask"]);
    expect(tools[0]?.parameters).toMatchObject({
      properties: { html: { type: "string" }, urgent: { type: "string", optional: true } },
      required: ["html"],
    });
    expect(JSON.stringify(tools[0]?.parameters)).toContain(
      "only when the user must act now; one sentence saying why",
    );
  });

  it.each(["worker", "", "documentalist", "orchestrator"])(
    "%s gets the shadowed `ask` too, and the status command",
    (profile) => {
      const { commands, tools } = loaded(profile);
      expect(commands).toEqual(["overlord-ask"]);
      expect(tools.map((t) => t.name)).toEqual(["ask"]);
    },
  );

  it("a worker's `ask` reaches overlordd with its urgent reason, and none when it gives none", async () => {
    const { raised } = fakeOverlordd({ id: 3 });
    const worker = loaded("worker").tools[0];
    await worker?.execute("toolu_u", { html: YES_NO, urgent: "the deploy window closes at noon" });
    await worker?.execute("toolu_v", { html: YES_NO });
    expect(raised.map((r) => JSON.parse(r ?? ""))).toEqual([
      { call: "toolu_u", html: YES_NO, urgent: "the deploy window closes at noon" },
      { call: "toolu_v", html: YES_NO },
    ]);
  });

  it("a session overlord did not start gets nothing", () => {
    expect(loaded(undefined)).toEqual({ commands: [], tools: [] });
  });

  it("keeps the form through `overlord ask raise` and returns at once, naming the answer's marker", async () => {
    const { raised } = fakeOverlordd({ id: 7 });
    const out = await loaded("lead").tools[0]?.execute("toolu_1", { html: YES_NO });
    expect(raised.map((r) => JSON.parse(r ?? ""))).toEqual([{ call: "toolu_1", html: YES_NO }]);
    expect(out?.isError).toBeUndefined();
    expect(out?.content[0]?.text).toBe(
      "Shown to the user. Their answer arrives as their next message, opening with [ask toolu_1]: toolu_1 is this ask's id, which the main session's ask_show reads it by. Do not wait for it in this turn.",
    );
  });

  it("a form overlordd refuses is not shown, and says why", async () => {
    fakeOverlordd(new Error("Ann is no lead"));
    const out = await loaded("lead").tools[0]?.execute("toolu_2", { html: YES_NO });
    expect(out?.isError).toBeTrue();
    expect(out?.content[0]?.text).toBe("Not shown: overlord ask raise failed: Ann is no lead.");
  });

  it("a session without its token shows nothing, and says why", async () => {
    delete process.env["OVERLORD_URL"];
    delete process.env["OVERLORD_TOKEN"];
    const out = await loaded("lead").tools[0]?.execute("toolu_4", { html: YES_NO });
    expect(out?.isError).toBeTrue();
    expect(out?.content[0]?.text).toContain("Not shown: no OVERLORD_URL and OVERLORD_TOKEN");
  });

  // The rows the transcript (`crates/overlord/src/api/transcript.rs` `form_problem`) and the web are tested with.
  it.each(rules.form)("answers the row as the shared rule does", async ({ html, problem }) => {
    fakeOverlordd({ id: 1 });
    const out = await loaded("lead").tools[0]?.execute("toolu_3", { html });
    expect({ isError: out?.isError, text: out?.content[0]?.text }).toEqual(
      problem === null
        ? { isError: undefined, text: expect.stringContaining("Shown to the user") }
        : { isError: true, text: `Not shown: ${problem}.` },
    );
  });
});
