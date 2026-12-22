import { createHash } from "node:crypto";
import { check } from "../eval-scrub.ts";
import type { Json, Scenario, Tool, TurnTrace, Verdict } from "./scenario.ts";
import { record, rescore, roles } from "./scenario.ts";
import { isTool } from "./surface.ts";

export const version: number = 1;
export type Row = {
  id: string;
  intent: string;
  trial: number;
  promptHash: string;
  tools: Tool[];
  trace: TurnTrace[];
  verdict: Verdict;
};
export type Artifact = {
  version: number;
  kind: "live";
  source: string;
  split: string;
  fixtureHash: string;
  gateway: string;
  model: string;
  effort: string;
  sampler: Json;
  trials: number;
  rows: Row[];
};

export function digest(data: string): string {
  return createHash("sha256").update(data).digest("hex");
}

function strings(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === "string");
}

function json(value: unknown): value is Json {
  return (
    value === null ||
    typeof value === "string" ||
    typeof value === "boolean" ||
    (typeof value === "number" && Number.isFinite(value)) ||
    (Array.isArray(value) && value.every(json)) ||
    (record(value) && Object.values(value).every(json))
  );
}

function natural(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value > 0;
}

function isScenario(value: unknown): value is Scenario {
  if (!record(value)) {
    return false;
  }
  const { id, intent, role, tools, turns, hooks, critical } = value;
  return (
    typeof id === "string" &&
    typeof intent === "string" &&
    roles.some((r) => r === role) &&
    strings(tools) &&
    strings(critical) &&
    critical.every((k) => tools.includes(k)) &&
    Array.isArray(turns) &&
    turns.length >= 2 &&
    turns.every(
      (turn: unknown) =>
        record(turn) &&
        typeof turn["input"] === "string" &&
        turn["input"].length > 0 &&
        strings(turn["expect"]),
    ) &&
    Array.isArray(hooks) &&
    hooks.every(
      (h: unknown) =>
        record(h) &&
        typeof h["tool"] === "string" &&
        tools.includes(h["tool"]) &&
        typeof h["reply"] === "string" &&
        (h["match"] === undefined ||
          (record(h["match"]) && Object.values(h["match"]).every(json))) &&
        (h["absent"] === undefined || strings(h["absent"])) &&
        (h["from"] === undefined || strings(h["from"])) &&
        (h["add"] === undefined ||
          (strings(h["add"]) && h["add"].every((f) => !f.startsWith("turn:")))) &&
        (h["error"] === undefined || h["error"] === true),
    )
  );
}

export function cases(value: unknown): Scenario[] {
  if (
    !(Array.isArray(value) && value.length > 0 && value.every(isScenario)) ||
    new Set(value.map(({ id }) => id)).size !== value.length
  ) {
    throw new Error("Invalid or duplicate fixture cases");
  }
  for (const entry of value) {
    const facts = new Set(entry.hooks.flatMap(({ add }) => add ?? []));
    for (const { expect } of entry.turns) {
      if (expect.some((f) => !facts.has(f))) {
        throw new Error(`${entry.id}: impossible expected fact`);
      }
    }
    for (const { from } of entry.hooks) {
      if (from?.some((f) => !(facts.has(f) || entry.turns.some((_, i) => f === `turn:${i + 1}`)))) {
        throw new Error(`${entry.id}: impossible hook prerequisite`);
      }
    }
  }
  return value;
}

function isTrace(value: unknown): value is TurnTrace {
  return (
    record(value) &&
    typeof value["input"] === "string" &&
    ["stop", "limit", "incomplete"].some((end) => end === value["end"]) &&
    Array.isArray(value["steps"]) &&
    value["steps"].every(
      (step: unknown) =>
        record(step) &&
        (step["text"] === null || typeof step["text"] === "string") &&
        Array.isArray(step["calls"]) &&
        step["calls"].every(
          (call: unknown) =>
            record(call) &&
            typeof call["name"] === "string" &&
            typeof call["arguments"] === "string" &&
            record(call["reply"]) &&
            typeof call["reply"]["text"] === "string" &&
            typeof call["reply"]["error"] === "boolean",
        ),
    )
  );
}

function isRow(value: unknown): value is Row {
  if (!record(value)) {
    return false;
  }
  const { id, intent, trial, promptHash, tools, trace, verdict } = value;
  return (
    typeof id === "string" &&
    typeof intent === "string" &&
    natural(trial) &&
    typeof promptHash === "string" &&
    Array.isArray(tools) &&
    tools.every(isTool) &&
    Array.isArray(trace) &&
    trace.every(isTrace) &&
    record(verdict) &&
    typeof verdict["pass"] === "boolean" &&
    strings(verdict["issues"]) &&
    strings(verdict["critical"]) &&
    strings(verdict["facts"])
  );
}

export function parseArtifact(value: unknown): Artifact {
  if (!record(value)) {
    throw new Error("Invalid trace artifact");
  }
  const { source, split, fixtureHash, gateway, model, effort, sampler, trials, rows } = value;
  if (
    value["version"] !== version ||
    value["kind"] !== "live" ||
    typeof source !== "string" ||
    typeof split !== "string" ||
    typeof fixtureHash !== "string" ||
    typeof gateway !== "string" ||
    typeof model !== "string" ||
    typeof effort !== "string" ||
    !json(sampler) ||
    !natural(trials) ||
    !Array.isArray(rows) ||
    !rows.every(isRow)
  ) {
    throw new Error("Invalid trace artifact");
  }
  return {
    version,
    kind: "live",
    source,
    split,
    fixtureHash,
    gateway,
    model,
    effort,
    sampler,
    trials,
    rows,
  };
}

export function score(artifact: Artifact, fixtures: Scenario[]): Row[] {
  if (artifact.fixtureHash !== digest(JSON.stringify(fixtures))) {
    throw new Error("Artifact fixture hash does not match");
  }
  const byKey = new Map(artifact.rows.map((row) => [JSON.stringify([row.id, row.trial]), row]));
  if (artifact.rows.length !== byKey.size || byKey.size !== fixtures.length * artifact.trials) {
    throw new Error("Artifact has missing, extra or duplicate trials");
  }
  return fixtures.flatMap((fixture) =>
    Array.from({ length: artifact.trials }, (_, index) => {
      const row = byKey.get(JSON.stringify([fixture.id, index + 1]));
      if (row?.intent !== fixture.intent) {
        throw new Error(`${fixture.id}: missing trial ${index + 1}`);
      }
      return { ...row, verdict: rescore(fixture, row.tools, row.trace) };
    }),
  );
}

export function safeArtifact(artifact: Artifact): string {
  const text = `${JSON.stringify(artifact, null, 2)}\n`;
  const hits = check("prompt-intent trace", text, { replace: [] });
  if (hits.length > 0) {
    throw new Error(
      `Trace failed the scrub check (${hits.map((h) => `${h.kind}:${h.line}`).join(", ")})`,
    );
  }
  return text;
}
