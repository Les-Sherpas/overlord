// `bun test` from this directory: the extension against a fake `pi` that records what it registers.
import { afterEach, describe, expect, test as it } from "bun:test";
import process from "node:process";
import rules from "../crates/overlord-core/tests/fixtures/lead-rules.json" with { type: "json" };
import register from "./overlord-ticket-card.ts";

type Tool = {
  name: string;
  parameters: unknown;
  execute: (
    id: string,
    params: unknown,
  ) => Promise<{ content: { text: string }[]; isError?: boolean }>;
};

/** The env of a session of `profile` (`lead` is the main session's; none: a session overlord did not start). */
const IDENTITY = ["OVERLORD_SESSION", "OVERLORD_PROFILE", "OVERLORD_MAIN"] as const;

function setSession(profile: string | undefined): void {
  for (const name of IDENTITY) delete process.env[name];
  if (profile === undefined) return;
  process.env["OVERLORD_SESSION"] = profile === "lead" ? "Lead" : "Ann";
  process.env["OVERLORD_PROFILE"] = profile;
  if (profile === "lead") process.env["OVERLORD_MAIN"] = "1";
}

const saved = Object.fromEntries(IDENTITY.map((name) => [name, process.env[name]]));

afterEach(() => {
  for (const name of IDENTITY) {
    const value = saved[name];
    if (value === undefined) delete process.env[name];
    else process.env[name] = value;
  }
});

/** What the extension registers in a session of `profile` (none: a session overlord did not start). */
function loaded(profile: string | undefined): { tools: Tool[]; commands: string[] } {
  setSession(profile);
  const tools: Tool[] = [];
  const commands: string[] = [];
  // omp's typebox, as far as the extension uses it.
  const Type = {
    Array: (items: unknown, options: Record<string, unknown>) => ({
      items,
      type: "array",
      ...options,
    }),
    Literal: (value: string) => ({ const: value }),
    Object: (properties: Record<string, unknown>) => ({
      properties,
      required: Object.keys(properties),
      type: "object",
    }),
    String: () => ({ type: "string" }),
    Union: (anyOf: unknown[], options: Record<string, unknown>) => ({ anyOf, ...options }),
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

describe("overlord-ticket-card", () => {
  it("the main session gets the tool and the status command", () => {
    const { commands, tools } = loaded("lead");
    expect(commands).toEqual(["overlord-ticket-card"]);
    expect(tools.map((t) => t.name)).toEqual(["ticket_card"]);
    expect(tools[0]?.parameters).toMatchObject({
      properties: {
        kind: {
          anyOf: [{ const: "ready" }, { const: "merged" }, { const: "live" }, { const: "upgrade" }],
        },
        slugs: { items: { type: "string" }, type: "array" },
      },
      required: ["kind", "slugs"],
    });
  });

  it.each(["worker", "", "documentalist", "orchestrator"])(
    "%s gets the status command and no tool",
    (profile) => {
      expect(loaded(profile)).toEqual({ commands: ["overlord-ticket-card"], tools: [] });
    },
  );

  it("a session overlord did not start gets nothing", () => {
    expect(loaded(undefined)).toEqual({ commands: [], tools: [] });
  });

  it("returns at once, saying what was shown", async () => {
    const tool = loaded("lead").tools[0];
    const out = await tool?.execute("call-1", {
      kind: "upgrade",
      slugs: ["install-cats", "backup-host-key"],
    });
    expect(out?.isError).toBeUndefined();
    expect(out?.content[0]?.text).toBe(
      "Shown to the user as a card: upgrade: install-cats, backup-host-key.",
    );
  });

  // The rows the transcript (`crates/overlord-core/src/ticket_card.rs`) and the web are tested with.
  it.each(rules.card)(
    "answers $kind $slugs as the shared rule does",
    async ({ kind, slugs, problem }) => {
      const tool = loaded("lead").tools[0];
      const out = await tool?.execute("call-1", { kind, slugs });
      expect({ isError: out?.isError, text: out?.content[0]?.text }).toEqual(
        problem === null
          ? {
              isError: undefined,
              text: `Shown to the user as a card: ${kind}: ${[slugs].flat().join(", ")}.`,
            }
          : { isError: true, text: `Not shown: ${problem}.` },
      );
    },
  );
});
