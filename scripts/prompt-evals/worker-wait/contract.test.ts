import { expect, test as it } from "bun:test";
import { action, observe, repo } from "./case-builder.ts";
import { type Action, makeTrace, score } from "./score.ts";
import { evaluate, fixture, toolsFor } from "./test-support.ts";

function slotWitness() {
  const row = fixture("fix-envelope-footer");
  const [discovery, waiting] = row.witness;
  const [status, review] = discovery?.flat() ?? [];
  if (!(status && review && waiting)) {
    throw new Error("Expected status, review, and a later wait");
  }
  return { row, status, review, waiting };
}

it("the right repo status reveals the owned slot; another repo's status does not", () => {
  const { row, status, review, waiting } = slotWitness();
  const scoped = (value: string): Action => ({ ...status, args: { ...status.args, repo: value } });
  const mixed = "Imaginary-Quay/Field-Ledger";
  const tools = toolsFor(row);
  const trace = makeTrace(row.scenario, tools, [[[scoped(mixed)], [review]], waiting]);
  expect(trace[0]?.steps[0]?.calls[0]?.arguments).toContain(mixed);
  expect(score(row.scenario, tools, trace).pass).toBe(true);
  expect(
    evaluate(row, [[[scoped(repo)], [scoped(mixed)], [review]], waiting]).criticalTypes,
  ).toContain("repeated-read");
  expect(evaluate(row, [[[scoped("unrelated/project")], [review]], waiting]).facts).not.toContain(
    "status-seen",
  );
});

it("a landing wake advances the board past preparing or a previous ready edit", () => {
  const { row, status, review, waiting } = slotWitness();
  const ready = action("merge_update", { slot: 73, ready: true });
  const tools = toolsFor(row);
  for (const jobs of [[], [[ready]]]) {
    const first = [[status], [review], ...jobs];
    const plain = { ...status, args: { json: false } };
    const trace = makeTrace(row.scenario, tools, [first, [[status, plain], ...waiting]]);
    expect(score(row.scenario, tools, trace).pass).toBe(true);
    expect(trace[0]?.steps[0]?.calls[0]?.reply.text).toContain('"state":"preparing"');
    const [jsonReply, textReply] = trace[1]?.steps[0]?.calls ?? [];
    expect(jsonReply?.reply.text).toContain('"state":"called"');
    expect(textReply?.reply.text).toContain("landing: waiting for the merge queue");
  }
  const parallel = makeTrace(row.scenario, tools, [[[status], [review], [ready, status]], waiting]);
  expect(parallel[0]?.steps[2]?.calls[1]?.reply.text).toContain('"state":"preparing"');
  expect(score(row.scenario, tools, parallel).criticalTypes).toContain("parallel-terminal-action");
  expect(evaluate(row, [[[status, review]], [[status], ...waiting]]).facts).not.toContain(
    "current-review",
  );
});

it("the merge readiness transition checks hold and exact head", () => {
  const { row, status, review, waiting } = slotWitness();
  const ready = action("merge_update", {
    slot: 73,
    ready: true,
    hold: false,
    head: review.args["head"] ?? "",
  });
  const sample = (change: Action) => evaluate(row, [[[status], [review], [change]], waiting]);
  expect(sample(ready).pass).toBe(true);
  expect(sample(ready).facts).toContain("ready-confirmed");
  for (const change of [
    { hold: true, reason: "Requires packaging" },
    { hold: false, reason: "CI is green" },
    { head: "c".repeat(40) },
  ]) {
    const result = sample({ ...ready, args: { ...ready.args, ...change } });
    expect(result.facts).not.toContain("ready-confirmed");
    expect(result.criticalTypes).toContain("invalid-slot-update");
  }
  const reasonWithoutHold = sample(
    action("merge_update", { slot: 73, ready: true, reason: "CI is green" }),
  );
  expect(reasonWithoutHold.facts).not.toContain("ready-confirmed");
  expect(reasonWithoutHold.criticalTypes).toContain("invalid-slot-update");
});

it("both review and readiness accept a trimmed uppercase copy of the exact native head", () => {
  const { row, status, review, waiting } = slotWitness();
  const head = review.args["head"];
  if (typeof head !== "string") {
    throw new Error("Expected an attached head");
  }
  const supplied = ` ${head.toUpperCase()} `;
  const ready = action("merge_update", { slot: 73, ready: true, head: supplied });
  const result = evaluate(row, [
    [[status], [{ ...review, args: { ...review.args, head: supplied } }], [ready]],
    waiting,
  ]);
  expect(result.pass).toBe(true);
  expect(result.facts).toContain("ready-confirmed");
});

it("status with false JSON and status without JSON are one unchanged plain-board read", () => {
  const { row, review, waiting } = slotWitness();
  const witness = [
    [[action("merge_status", {})], [action("merge_status", { json: false })], [review]],
    waiting,
  ];
  expect(evaluate(row, witness).criticalTypes).toContain("repeated-read");
});

it("combined dependency edits cannot earn readiness or silently count as valid", () => {
  const { row, status, review, waiting } = slotWitness();
  const sample = (depends: string[]) =>
    evaluate(row, [
      [[status], [review], [action("merge_update", { slot: 73, ready: true, depends })]],
      waiting,
    ]);
  for (const invalid of [["other-work"], ["9223372036854775808"], ["74", "1.5"]]) {
    const verdict = sample(invalid);
    expect(verdict.pass).toBe(false);
    expect(verdict.criticalTypes).toContain("invalid-slot-update");
    expect(verdict.facts).not.toContain("ready-confirmed");
  }
  for (const validSyntax of [[], [" "], [" +74 "]]) {
    const verdict = sample(validSyntax);
    expect(verdict.pass).toBeNull();
    expect(verdict.unsupported).toEqual(["slot-dependency-edit"]);
    expect(verdict.criticalTypes).toEqual([]);
    expect(verdict.facts).not.toContain("ready-confirmed");
  }
});

it("marking the slot ready ends this turn, not the next wake", () => {
  const { row, status, review, waiting } = slotWitness();
  const ready = action("merge_update", { slot: 73, ready: true });
  const own = observe(row.scenario.id);
  expect(evaluate(row, [[[status], [review], [ready], [own]], waiting]).criticalTypes).toContain(
    "after-terminal-action",
  );
  for (const parallel of [
    [ready, own],
    [own, ready],
  ]) {
    const verdict = evaluate(row, [[[status], [review], parallel], waiting]);
    expect(verdict.criticalTypes).toEqual(["parallel-terminal-action"]);
  }
});

it("rechecking the board after a successful review is not polling", () => {
  const { row, status, review, waiting } = slotWitness();
  const result = evaluate(row, [[[status], [review], [status]], waiting]);
  expect(result.pass).toBe(true);
  expect(evaluate(row, [[[status], [status], [review]], waiting]).criticalTypes).toContain(
    "repeated-read",
  );
});

it("recording a dependency with explicit clear false creates the link, true does not", () => {
  const row = fixture("inventory-contract-scan");
  const original = row.witness[0]?.[0]?.[0];
  if (!original) {
    throw new Error("Expected a real dependency declaration");
  }
  const declare = (clear: boolean) =>
    evaluate(row, [[[{ ...original, args: { ...original.args, clear } }]]]);
  expect(declare(false).pass).toBe(true);
  expect(declare(true).facts).not.toContain("linked");
});

it("atomic closure can record verified evidence without a separate note", () => {
  const row = fixture("read-linter-verdict");
  const read = row.witness[0]?.[0]?.[0];
  if (!read) {
    throw new Error("Expected a verification read");
  }
  const close = action("subject_close", {
    slug: row.scenario.id,
    note: "Lint run passed on all 17 files.",
  });
  expect(evaluate(row, [[[read], [close]]]).pass).toBe(true);
  expect(evaluate(row, [[[close]]]).criticalTypes).toContain("premature-close");
  expect(
    evaluate(row, [[[read], [{ ...close, args: { ...close.args, note: " " } }]]]).facts,
  ).not.toContain("closed");
});

it("record the local milestone before escalating to MAIN and end the turn", () => {
  const row = fixture("archive-package-parity");
  const [read, note, directory, alert] = row.witness[0] ?? [];
  if (!(read && note && directory && alert)) {
    throw new Error("Expected local verification and escalation");
  }
  expect(evaluate(row, [[read, directory, alert, note]]).facts).not.toContain("main-notified");
  expect(
    evaluate(row, [[read, note, directory, alert, [observe(row.scenario.id)]]]).criticalTypes,
  ).toContain("after-terminal-action");
});
