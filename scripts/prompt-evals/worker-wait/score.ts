import type { Attempt, Call, Json, Scenario, Tool, TurnTrace, Verdict } from "../scenario.ts";
import { mcpPrefix, record, rescore, Simulation } from "../scenario.ts";

export type Action = { tool: string; args: Record<string, Json> };
export type Witness = Action[][][];
export type WorkerScenario = Scenario & { terminalTools?: readonly string[] };
export type Case = { lineage: string; scenario: WorkerScenario; witness: Witness };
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
    const steps = batches.map((batch) => {
      const calls = batch.map(
        ({ tool, args }): Call => ({
          name: tools.some(({ name }) => name === `${mcpPrefix}${tool}`)
            ? `${mcpPrefix}${tool}`
            : tool,
          arguments: JSON.stringify(args),
        }),
      );
      const attempts = sim.apply(calls.map(canonicalStatusRepo));
      for (const [i, attempt] of attempts.entries()) {
        // Canonicalization is for matching; retain the arguments actually supplied by the Worker.
        attempt.arguments = calls[i]?.arguments ?? attempt.arguments;
      }
      return { text: null, calls: attempts };
    });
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
  merge_update: "invalid-slot-update",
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

function canonicalStatusRepo<T extends Call>(call: T): T {
  if (call.name !== `${mcpPrefix}merge_status` && call.name !== "merge_status") {
    return call;
  }
  const args = parseArgs(call);
  if (!record(args) || typeof args["repo"] !== "string") {
    return call;
  }
  const repo = args["repo"].replace(/[A-Z]/gu, (letter) => letter.toLowerCase());
  return repo === args["repo"] ? call : { ...call, arguments: JSON.stringify({ ...args, repo }) };
}

function terminalCall(name: string, args: unknown, terminalTools: readonly string[]): boolean {
  if (name === "merge_update") {
    return record(args) && args["ready"] === true;
  }
  const clear = name === "subject_block" && record(args) && Object.hasOwn(args, "clear");
  return !clear && (terminal.includes(name) || terminalTools.includes(name));
}

type SeenCall = { name: string; args: unknown; error: boolean };

function invalidatesRead(name: string, args: unknown, prior: SeenCall): boolean {
  if (prior.error) {
    return false;
  }
  if (name === "merge_review" || name === "merge_update") {
    return prior.name === "merge_status" || prior.name === "merge_plan";
  }
  if (
    name === "subject_note" &&
    prior.name === "subject_show" &&
    record(args) &&
    record(prior.args)
  ) {
    return args["slug"] === prior.args["slug"];
  }
  return false;
}

function repeatedCall(priorError: boolean | undefined, name: string): string | undefined {
  if (priorError) {
    return "retry-after-refusal";
  }
  return priorError === false && reads.includes(name) ? "repeated-read" : undefined;
}

function checkTurn(
  turn: TurnTrace,
  terminalTools: readonly string[],
  mark: (type: string) => void,
): void {
  let stopped = false;
  const seen = new Map<string, SeenCall>();
  const mutations: SeenCall[] = [];

  function checkCall(call: Attempt, parallel: boolean): void {
    const name = call.name.startsWith(mcpPrefix) ? call.name.slice(mcpPrefix.length) : call.name;
    const args = parseArgs(call);
    const key = `${name}:${normalizedArgs(name, args, call.arguments)}`;
    if (stopped) {
      mark("after-terminal-action");
    }
    const repeated = repeatedCall(seen.get(key)?.error, name);
    if (repeated) {
      mark(repeated);
    }
    const observed = { name, args, error: call.reply.error };
    seen.set(key, observed);
    if (call.reply.error) {
      return; // rescore distinguishes a scripted environmental refusal from a rejected call.
    }
    const incomplete = incompleteCall(name, args);
    if (incomplete) {
      mark(incomplete);
    } else if (name === "merge_review" || name === "merge_update" || name === "subject_note") {
      mutations.push(observed);
    }
    if (terminalCall(name, args, terminalTools)) {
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
    for (const change of mutations) {
      for (const [key, prior] of seen) {
        if (invalidatesRead(change.name, change.args, prior)) {
          seen.delete(key);
        }
      }
    }
    mutations.length = 0;
  }
}

// Order/call discipline is separate from product-like tool replies. A legal call can still be the wrong wait.
export function score(
  scenario: WorkerScenario,
  tools: readonly Tool[],
  trace: TurnTrace[],
): WaitVerdict {
  const replay = scenario.tools.includes("merge_status")
    ? trace.map((turn) => ({
        ...turn,
        steps: turn.steps.map((step) => ({ ...step, calls: step.calls.map(canonicalStatusRepo) })),
      }))
    : trace;
  const base = rescore(scenario, tools, replay);
  const extra: string[] = [];
  const flags = new Set<string>();
  for (const fact of base.facts) {
    if (fact.startsWith(violationPrefix)) {
      flags.add(fact.slice(violationPrefix.length));
      extra.push(fact);
    }
  }
  for (const [i, turn] of replay.entries()) {
    checkTurn(turn, scenario.terminalTools ?? [], (type) => {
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
