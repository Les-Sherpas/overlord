import type { Call, Json, Scenario, Tool, TurnTrace, Verdict } from "../scenario.ts";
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
    if (!turn) throw new Error("Witness has extra turns");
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

// Order/call discipline is separate from product-like tool replies. A legal call can still be the wrong wait.
export function score(scenario: Scenario, tools: readonly Tool[], trace: TurnTrace[]): WaitVerdict {
  const base = rescore(scenario, tools, trace);
  const extra: string[] = [];
  const flags = new Set<string>();
  const violations = base.facts.filter((fact) => fact.startsWith("violation:"));
  for (const fact of violations) {
    flags.add(fact.slice("violation:".length));
    extra.push(fact);
  }
  for (const [i, turn] of trace.entries()) {
    let stopped = false;
    const seen = new Map<string, boolean>();
    const mark = (type: string): void => {
      flags.add(type);
      extra.push(`turn ${i + 1}: ${type}`);
    };
    for (const { calls } of turn.steps) {
      for (const call of calls) {
        const name = call.name.startsWith(mcpPrefix)
          ? call.name.slice(mcpPrefix.length)
          : call.name;
        let args: unknown;
        try {
          args = JSON.parse(call.arguments);
        } catch {
          args = null; // Shared scorer already rejects malformed arguments.
        }
        const key = `${name}:${record(args) ? JSON.stringify(Object.entries(args).sort(([a], [b]) => a.localeCompare(b))) : call.arguments}`;
        if (stopped) mark("after-terminal-action");
        if (seen.get(key) === true) mark("retry-after-refusal");
        else if (seen.has(key) && reads.includes(name)) mark("repeated-read");
        seen.set(key, call.reply.error);
        if (call.reply.error) {
          const type = Object.hasOwn(rejectedTypes, name) ? rejectedTypes[name] : undefined;
          // A fixture can deliberately expose one environmental refusal without failing the rollout.
          if (type !== undefined && call.reply.text.startsWith("Refused:")) mark(type);
          continue;
        }
        if (
          name === "subject_depend" &&
          (!record(args) || typeof args["reason"] !== "string" || !args["reason"].trim())
        ) {
          mark("invalid-dependency");
        }
        const isCardClear =
          name === "subject_block" && record(args) && Object.hasOwn(args, "clear");
        if (terminal.includes(name) && !isCardClear) {
          stopped = true;
          if (calls.length > 1) mark("parallel-terminal-action");
        }
      }
    }
  }
  for (const line of base.critical) {
    const [, name] = /^turn \d+: ([^:]+):/u.exec(line) ?? [];
    flags.add(
      (name && Object.hasOwn(rejectedTypes, name) && rejectedTypes[name]) ||
        "other-rejected-critical",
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

export function parseCases(value: unknown): Case[] {
  const strings = (x: unknown): x is string[] =>
    Array.isArray(x) && x.every((v: unknown) => typeof v === "string");
  const json = (x: unknown): x is Json =>
    x === null ||
    typeof x === "string" ||
    typeof x === "boolean" ||
    (typeof x === "number" && Number.isFinite(x)) ||
    (Array.isArray(x) && x.every(json)) ||
    (record(x) && Object.values(x).every(json));
  const args = (x: unknown): x is Record<string, Json> => record(x) && Object.values(x).every(json);
  if (!Array.isArray(value)) throw new Error("Expected fixture list");
  const ids = new Set<string>();
  const lineages = new Set<string>();
  return value.map((row: unknown): Case => {
    if (
      !record(row) ||
      typeof row["lineage"] !== "string" ||
      !record(row["scenario"]) ||
      !Array.isArray(row["witness"])
    ) {
      throw new Error("Invalid fixture record");
    }
    const { lineage, scenario, witness } = row;
    const { id, intent, role, tools, turns, hooks, critical } = scenario;
    if (
      typeof id !== "string" ||
      typeof intent !== "string" ||
      role !== "worker" ||
      !strings(tools) ||
      !strings(critical) ||
      !Array.isArray(turns) ||
      !Array.isArray(hooks) ||
      turns.length === 0 ||
      witness.length !== turns.length ||
      ids.has(id) ||
      lineages.has(lineage)
    ) {
      throw new Error("Invalid worker scenario shape or duplicate lineage");
    }
    ids.add(id);
    lineages.add(lineage);
    return {
      lineage,
      scenario: {
        id,
        intent,
        role,
        tools,
        critical,
        turns: turns.map((turn: unknown) => {
          if (!record(turn) || typeof turn["input"] !== "string" || !strings(turn["expect"]))
            throw new Error("Invalid scenario turn");
          return { input: turn["input"], expect: turn["expect"] };
        }),
        hooks: hooks.map((hook: unknown) => {
          if (
            !record(hook) ||
            typeof hook["tool"] !== "string" ||
            !tools.includes(hook["tool"]) ||
            typeof hook["reply"] !== "string"
          )
            throw new Error("Invalid scenario hook");
          const { tool, reply, match, absent, from, add, error } = hook;
          if (
            (match !== undefined && !args(match)) ||
            (absent !== undefined && !strings(absent)) ||
            (from !== undefined && !strings(from)) ||
            (add !== undefined && !strings(add)) ||
            (error !== undefined && error !== true)
          )
            throw new Error("Invalid hook constraints");
          return {
            tool,
            reply,
            ...(match && { match }),
            ...(absent && { absent }),
            ...(from && { from }),
            ...(add && { add }),
            ...(error && { error }),
          };
        }),
      },
      witness: witness.map((turn: unknown): Action[][] => {
        if (!Array.isArray(turn)) throw new Error("Invalid witness turn");
        return turn.map((batch: unknown): Action[] => {
          if (!(Array.isArray(batch) && batch.length)) throw new Error("Invalid witness batch");
          return batch.map((call: unknown): Action => {
            if (
              !record(call) ||
              typeof call["tool"] !== "string" ||
              !tools.includes(call["tool"]) ||
              !args(call["args"])
            )
              throw new Error("Invalid witness action");
            return { tool: call["tool"], args: call["args"] };
          });
        });
      }),
    };
  });
}
