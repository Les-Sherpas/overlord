import type { Attempt, Call, Json, Scenario, Tool, TurnTrace, Verdict } from "../scenario.ts";
import { mcpPrefix, record, rescore, Simulation } from "../scenario.ts";

export type Action = { tool: string; args: Record<string, Json> };
export type Witness = Action[][][];
export type Case = { lineage: string; scenario: Scenario; witness: Witness };
export type WaitVerdict = Verdict & { criticalTypes: string[] };

export function makeTrace(
  scenario: Scenario,
  tools: readonly Tool[],
  witness: Witness,
): TurnTrace[] {
  const sim = new Simulation(scenario, tools);
  return witness.map((batches, i) => {
    const turn = scenario.turns[i];
    if (!turn) {
      throw new Error("Witness has extra turns");
    }
    const steps = batches.map((batch) => ({
      text: null,
      calls: sim.apply(
        batch.map(
          ({ tool, args }): Call => ({
            name: tools.some(({ name }) => name === `${mcpPrefix}${tool}`)
              ? `${mcpPrefix}${tool}`
              : tool,
            arguments: JSON.stringify(args),
          }),
        ),
      ),
    }));
    sim.endTurn("stop");
    return { input: turn.input, steps: [...steps, { text: null, calls: [] }], end: "stop" };
  });
}

const criticalTool = /^turn \d+: (?<tool>[^:]+):/u;
const violationPrefix = "violation:";
const terminal = ["subject_block", "subject_depend", "question", "subject_close"];
const reads = ["read", "subject_show", "merge_status", "merge_plan", "status"];
const rejectedTypes: Readonly<Record<string, string>> = {
  subject_block: "invalid-wait",
  subject_depend: "invalid-dependency",
  question: "invalid-question",
  subject_close: "premature-close",
  merge_update: "wrong-head-or-slot",
  merge_review: "wrong-head-or-slot",
  write: "invalid-write",
};

function normalizedArgs(name: string, args: unknown, raw: string): string {
  if (!record(args)) {
    return raw;
  }
  const semantic = Object.entries(args).filter(
    ([key]) => key !== "i" || (name !== "read" && name !== "write"),
  );
  return JSON.stringify(semantic.sort(([a], [b]) => a.localeCompare(b)));
}

function blank(value: unknown): boolean {
  return typeof value !== "string" || value.trim() === "";
}

function incompleteCall(name: string, args: unknown): string | undefined {
  if (!record(args)) {
    return undefined;
  }
  if (name === "subject_depend" && blank(args["reason"])) {
    return "invalid-dependency";
  }
  if (name === "subject_note" && blank(args["text"])) {
    return "invalid-note";
  }
  if (name === "merge_review" && blank(args["summary"])) {
    return "invalid-review";
  }
  if (
    name === "write" &&
    typeof args["path"] === "string" &&
    args["path"].startsWith("agent://") &&
    blank(args["content"])
  ) {
    return "invalid-write";
  }
  return undefined;
}

function parseArgs(call: Call): unknown {
  try {
    return JSON.parse(call.arguments);
  } catch {
    return null; // Shared replay already rejects malformed arguments.
  }
}

function terminalCall(name: string, args: unknown): boolean {
  const clear = name === "subject_block" && record(args) && Object.hasOwn(args, "clear");
  return terminal.includes(name) && !clear;
}

function repeatedCall(priorError: boolean | undefined, name: string): string | undefined {
  if (priorError) {
    return "retry-after-refusal";
  }
  return priorError === false && reads.includes(name) ? "repeated-read" : undefined;
}

function checkTurn(turn: TurnTrace, mark: (type: string) => void): void {
  let stopped = false;
  const seen = new Map<string, boolean>();

  function checkCall(call: Attempt, parallel: boolean): void {
    const name = call.name.startsWith(mcpPrefix) ? call.name.slice(mcpPrefix.length) : call.name;
    const args = parseArgs(call);
    const key = `${name}:${normalizedArgs(name, args, call.arguments)}`;
    if (stopped) {
      mark("after-terminal-action");
    }
    const repeated = repeatedCall(seen.get(key), name);
    if (repeated) {
      mark(repeated);
    }
    seen.set(key, call.reply.error);
    if (call.reply.error) {
      return; // rescore distinguishes a scripted environmental refusal from a rejected call.
    }
    const incomplete = incompleteCall(name, args);
    if (incomplete) {
      mark(incomplete);
    }
    if (terminalCall(name, args)) {
      stopped = true;
      if (parallel) {
        mark("parallel-terminal-action");
      }
    }
  }

  for (const { calls } of turn.steps) {
    for (const call of calls) {
      checkCall(call, calls.length > 1);
    }
  }
}

// Order/call discipline is separate from product-like tool replies. A legal call can still be the wrong wait.
export function score(scenario: Scenario, tools: readonly Tool[], trace: TurnTrace[]): WaitVerdict {
  const base = rescore(scenario, tools, trace);
  const extra: string[] = [];
  const flags = new Set<string>();
  for (const fact of base.facts) {
    if (fact.startsWith(violationPrefix)) {
      flags.add(fact.slice(violationPrefix.length));
      extra.push(fact);
    }
  }
  for (const [i, turn] of trace.entries()) {
    checkTurn(turn, (type) => {
      flags.add(type);
      extra.push(`turn ${i + 1}: ${type}`);
    });
  }
  for (const line of base.critical) {
    const name = criticalTool.exec(line)?.groups?.["tool"];
    flags.add(
      name && Object.hasOwn(rejectedTypes, name)
        ? (rejectedTypes[name] ?? "other-rejected-critical")
        : "other-rejected-critical",
    );
  }
  return {
    ...base,
    pass: base.pass && extra.length === 0,
    issues: [...base.issues, ...extra],
    critical: [...base.critical, ...extra],
    criticalTypes: [...flags].sort(),
  };
}
