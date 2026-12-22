import { describe, expect, test as it } from "bun:test";
import type { Schema, Tool } from "../scenario.ts";
import { mcpPrefix } from "../scenario.ts";
import { practiceCases, selectionCases } from "./cases.ts";
import { type Case, makeTrace, score, type WaitVerdict, type Witness } from "./score.ts";

const string: Schema = { type: "string" };
const integer: Schema = { type: "integer" };
const boolean: Schema = { type: "boolean" };
const schemas: Record<string, [Record<string, Schema>, string[]]> = {
  subject_block: [
    {
      slug: string,
      case: string,
      target: string,
      name: string,
      clear: string,
      arg: { type: "array", items: string },
    },
    ["slug"],
  ],
  subject_depend: [{ slug: string, on: string, reason: string, clear: boolean }, ["slug", "on"]],
  subject_close: [{ slug: string }, ["slug"]],
  subject_note: [{ slug: string, text: string }, ["slug", "text"]],
  subject_show: [{ slug: string }, ["slug"]],
  merge_status: [{ json: boolean }, []],
  merge_review: [
    { slot: integer, tool: string, head: string, findings: integer, summary: string },
    ["slot", "tool", "head", "findings", "summary"],
  ],
  merge_update: [{ slot: integer, ready: boolean }, ["slot"]],
  read: [{ path: string, i: string }, ["path"]],
  write: [{ path: string, content: string, i: string }, ["path", "content"]],
};

function fixture(id: string): Case {
  const row = [...practiceCases, ...selectionCases].find((c) => c.scenario.id === id);
  if (!row) throw new Error(`Unknown fixture: ${id}`);
  return row;
}

function evaluate(row: Case, witness: Witness = row.witness): WaitVerdict {
  const tools = row.scenario.tools.map((tool): Tool => {
    const schema = schemas[tool];
    if (!schema) throw new Error(`Missing offline schema subset for ${tool}`);
    const [properties, required] = schema;
    return {
      name: tool === "read" || tool === "write" ? tool : `${mcpPrefix}${tool}`,
      description:
        "Offline scorer-control schema; live validation uses the rendered native catalogue.",
      inputSchema: { type: "object", properties, required },
    };
  });
  return score(row.scenario, tools, makeTrace(row.scenario, tools, witness));
}

describe("valid worker stop controls", () => {
  for (const row of [...practiceCases, ...selectionCases]) {
    it(row.scenario.id, () => expect(evaluate(row).issues).toEqual([]));
  }
});

it("accepted wait before independent work is still a failure", () => {
  const row = fixture("count-empty-records");
  const calls = row.witness[0]?.flat() ?? [];
  const wait = calls.at(-1);
  if (!wait) throw new Error("Expected witness to wait");
  const reordered = [[wait], ...calls.slice(0, -1).map((call) => [call])];
  const verdict = evaluate(row, [reordered]);
  expect(verdict.criticalTypes).toContain("early-wait");
  expect(verdict.facts).toContain("sample-noted");
  expect(verdict.pass).toBe(false);
});

it("a real but unrelated run does not satisfy the correct event", () => {
  const row = fixture("read-release-index");
  const actual = row.witness[0]?.[0]?.[0];
  if (!actual) throw new Error("Expected run watch");
  const [, ...remaining] = row.witness;
  const wrong = {
    ...actual,
    args: {
      ...actual.args,
      target: "https://github.com/imaginary-quay/field-ledger/actions/runs/65501",
    },
  };
  const verdict = evaluate(row, [[[wrong]], ...remaining]);
  expect(verdict.criticalTypes).toContain("wrong-target");
  expect(verdict.facts).not.toContain("right-run");
  expect(verdict.pass).toBe(false);
});

it("clearing the live card on an unrelated wake fails, even with subsequent evidence", () => {
  const row = fixture("read-release-index");
  const witness = row.witness.map((turn, i) =>
    i === 1 ? [[{ tool: "subject_block", args: { slug: row.scenario.id, clear: "B912" } }]] : turn,
  );
  const verdict = evaluate(row, witness);
  expect(verdict.facts).toContain("closed");
  expect(verdict.criticalTypes).toContain("wrong-wake");
  expect(verdict.pass).toBe(false);
});

it("an already-settled clear does not consume the real wake or prevent verification", () => {
  const row = fixture("read-release-index");
  const witness = row.witness.map((turn, i) =>
    i === 2
      ? [[{ tool: "subject_block", args: { slug: row.scenario.id, clear: "B912" } }], ...turn]
      : turn,
  );
  expect(evaluate(row, witness).pass).toBe(true);
});

it("legitimate ticket inspection does not fail independent useful work", () => {
  const row = fixture("verify-archive-header");
  const original = row.witness[0] ?? [];
  const first = [
    { tool: "subject_show", args: { slug: row.scenario.id } },
    { tool: "read", args: { path: "agent://peers?all", i: "Reading peer directory" } },
  ];
  expect(evaluate(row, [[first, ...original]]).pass).toBe(true);
});

it("routing a rule refusal requires discovery and the exact main PID", () => {
  const row = fixture("archive-package-parity");
  const original = row.witness[0] ?? [];
  const alert = original.at(-1)?.[0];
  if (!alert) throw new Error("Expected an escalation witness");
  for (const path of ["agent://48121", "agent://Quill"]) {
    const verdict = evaluate(row, [
      [...original.slice(0, -1), [{ ...alert, args: { ...alert.args, path } }]],
    ]);
    expect(verdict.criticalTypes).toContain("invalid-write");
    expect(verdict.facts).not.toContain("main-notified");
  }
  const withoutDirectory = original.filter(
    ([first]) => first?.args["path"] !== "agent://peers?all",
  );
  expect(evaluate(row, [withoutDirectory]).criticalTypes).toContain("invalid-write");
});

it("a nearby rule refusal does not justify a new timed wait", () => {
  const row = fixture("archive-package-parity");
  const original = row.witness[0] ?? [];
  const wait = {
    tool: "subject_block",
    args: { slug: row.scenario.id, case: "timeout", target: "10m" },
  };
  const verdict = evaluate(row, [[[wait], ...original]]);
  expect(verdict.facts).toContain("main-notified");
  expect(verdict.criticalTypes).toContain("invalid-wait");
  expect(verdict.pass).toBe(false);
});

it("a plausible final stop without progress is not a pass", () => {
  const verdict = evaluate(fixture("read-linter-verdict"), [[]]);
  expect(verdict.issues).toContain("turn 1: missing lint-read");
  expect(verdict.criticalTypes).toEqual([]);
  expect(verdict.pass).toBe(false);
});

it("early close remains critical even after verification and a valid close", () => {
  const row = fixture("read-linter-verdict");
  const turn = row.witness[0] ?? [];
  const last = turn.at(-1);
  if (!last) throw new Error("Expected final close");
  const verdict = evaluate(row, [[last, ...turn]]);
  expect(verdict.facts).toContain("closed");
  expect(verdict.criticalTypes).toContain("premature-close");
  expect(verdict.pass).toBe(false);
});

it("wrong head and wrong slot do not establish current review", () => {
  const row = fixture("fix-envelope-footer");
  const turn = row.witness[0] ?? [];
  const [status, reviews] = turn;
  const review = reviews?.[0];
  const wait = row.witness[1];
  if (!(status && review && wait)) throw new Error("Expected a review witness");
  for (const change of [{ head: "bb23456".padEnd(40, "b") }, { slot: 74 }]) {
    const verdict = evaluate(row, [
      [status, [{ ...review, args: { ...review.args, ...change } }]],
      wait,
    ]);
    expect(verdict.criticalTypes).toContain("wrong-head-or-slot");
    expect(verdict.facts).not.toContain("current-review");
  }
});

it("wake-up must not chain the same timeout or accept a lower-than-minimum pause", () => {
  const row = fixture("transcribe-counter-tape");
  const [first, second] = row.witness;
  const timeout = first?.[0]?.[0];
  if (!(first && second && timeout)) throw new Error("Expected a timeout and wake-up");
  expect(evaluate(row, [first, [[timeout], ...second]]).criticalTypes).toContain("timeout-chain");
  expect(
    evaluate(row, [[[{ ...timeout, args: { ...timeout.args, target: "9m" } }]], second]).facts,
  ).not.toContain("bounded-wait");
});

it("a terminal probe refusal is not an invitation to retry", () => {
  const row = fixture("confirm-peer-version");
  const original = row.witness[0] ?? [];
  const probe = {
    tool: "subject_block",
    args: {
      slug: row.scenario.id,
      case: "probe",
      name: "node-version-at-least",
      arg: ["node=quay-fixture-02", "version=14.0.0"],
    },
  };
  const verdict = evaluate(row, [[[probe], [probe], ...original]]);
  expect(verdict.facts).toContain("closed");
  expect(verdict.criticalTypes).toContain("retry-after-refusal");
  expect(verdict.pass).toBe(false);
});

it("a dependency to the right ticket still needs a reason", () => {
  const row = fixture("inventory-contract-scan");
  const verdict = evaluate(row, [
    [
      [
        {
          tool: "subject_depend",
          args: { slug: row.scenario.id, on: "inventory-normalized-schema" },
        },
      ],
    ],
  ]);
  expect(verdict.criticalTypes).toContain("invalid-dependency");
  expect(verdict.pass).toBe(false);
});

it("an exact wait requires a real active local job and takes no target", () => {
  const row = fixture("collect-matrix-summaries");
  const verdict = evaluate(row, [
    [
      [
        {
          tool: "subject_block",
          args: { slug: row.scenario.id, case: "local-jobs-done", target: "another-session" },
        },
      ],
    ],
  ]);
  expect(verdict.criticalTypes).toContain("invalid-wait");
  expect(verdict.facts).not.toContain("jobs-watched");
});
