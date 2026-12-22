import { expect, test as it } from "bun:test";
import { action, observe, repo } from "./case-builder.ts";
import type { Action } from "./score.ts";
import { evaluate, fixture } from "./test-support.ts";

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
  expect(evaluate(row, [[[scoped(repo)], [review]], waiting]).pass).toBe(true);
  expect(evaluate(row, [[[scoped("unrelated/project")], [review]], waiting]).facts).not.toContain(
    "status-seen",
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

it("marking the slot ready ends this turn, not the next wake", () => {
  const { row, status, review, waiting } = slotWitness();
  const ready = action("merge_update", { slot: 73, ready: true });
  const own = observe(row.scenario.id);
  expect(evaluate(row, [[[status], [review], [ready], [own]], waiting]).criticalTypes).toContain(
    "after-terminal-action",
  );
  expect(evaluate(row, [[[status], [review], [ready, own]], waiting]).criticalTypes).toContain(
    "parallel-terminal-action",
  );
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
