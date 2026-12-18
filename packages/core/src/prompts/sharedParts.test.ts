import type { PartSummaryV1 } from "@overlord/api/client/types.gen";
import { PARTS, ROLES } from "@overlord/api/testing/roles";
import { describe, expect, it } from "vitest";
import {
  forkedText,
  isGeneratedPart,
  isOptionalShared,
  partFacts,
  partIdProblem,
  sharedPosition,
  sharedPositions,
  usedByMatrix,
  withInclude,
  withoutInclude,
} from "./sharedParts";

const part = (id: string) => PARTS.find((p) => p.id === id) as PartSummaryV1;
const stackOf = (role: string) => ROLES.roles.find((r) => r.role === role)?.stack ?? [];

describe("which shared parts a role can do without", () => {
  it("never the common prompt nor Overlord's peers text, any other shared part, no role's own", () => {
    expect(isGeneratedPart(part("peers"))).toBe(true);
    expect(isGeneratedPart(part("worker"))).toBe(false);
    expect(isGeneratedPart(part("lead-personality"))).toBe(false);
    expect(isOptionalShared(part("common"))).toBe(false);
    expect(isOptionalShared(part("peers"))).toBe(false);
    expect(isOptionalShared(part("merge"))).toBe(true);
    expect(isOptionalShared(part("worker"))).toBe(false);
  });
});

describe("a stack a role's include or exclude writes", () => {
  it("puts a shared part right before the role's own parts, or last, never before the common prompt", () => {
    expect(sharedPosition(stackOf("lead"), "beforeOwn")).toBe(3);
    expect(sharedPosition(stackOf("lead"), "last")).toBe(5);
    expect(
      sharedPosition(
        [{ disabledRules: [], part: "gone", position: 1, state: "missing" }],
        "beforeOwn",
      ),
    ).toBe(2);
    expect(sharedPosition([], "beforeOwn")).toBe(2);
  });

  it("places a new shared part in each role picked, in the roles' order, from the stacks given", () => {
    expect(sharedPositions(ROLES.roles, ["orchestrator", "lead"], "beforeOwn")).toEqual([
      { position: 3, role: "lead" },
      { position: sharedPosition(stackOf("orchestrator"), "beforeOwn"), role: "orchestrator" },
    ]);
    expect(sharedPositions(ROLES.roles, ["lead"], "last")).toEqual([{ position: 5, role: "lead" }]);
    expect(sharedPositions(ROLES.roles, [], "last")).toEqual([]);
  });

  it("inserts or drops the part and keeps every other part with the rules the role switches off", () => {
    const stack = stackOf("documentalist").map((i) =>
      i.part === "common" ? { ...i, disabledRules: ["voice"] } : i,
    );
    expect(withInclude(stack, "merge", 2)).toEqual([
      { disabledRules: ["voice"], part: "common" },
      { disabledRules: [], part: "merge" },
      { disabledRules: [], part: "peers" },
      { disabledRules: [], part: "documentalist" },
    ]);
    expect(withoutInclude(stack, "peers").map((i) => i.part)).toEqual(["common", "documentalist"]);
  });
});

describe("the Used by overview", () => {
  it("lists the shared parts then the roles' own, each with its place in every role's stack", () => {
    const rows = usedByMatrix(PARTS, ["lead", "worker", "orchestrator"]);
    expect(rows.map((r) => r.part.id).slice(0, 5)).toEqual([
      "common",
      "merge",
      "peers",
      "delivery-basics",
      "delegate-to-omp",
    ]);
    expect(rows.find((r) => r.part.id === "delegate-to-omp")?.places).toEqual([2, 5, null]);
    expect(rows.find((r) => r.part.id === "lead-system")?.places).toEqual([3, null, null]);
  });
});

describe("what a part says of itself", () => {
  it("says where a role's own part was forked from, and whether its source changed since", () => {
    const titleOf = (id: string) => part(id)?.title ?? id;
    expect(forkedText(part("worker"), titleOf)).toBe("");
    expect(
      forkedText({ forkedFrom: { part: "merge", revision: 3, sourceMoved: false } }, titleOf),
    ).toBe("forked from Merge procedure at revision 3");
    expect(
      forkedText({ forkedFrom: { part: "merge", revision: 3, sourceMoved: true } }, titleOf),
    ).toBe("forked from Merge procedure at revision 3 · it changed since");
  });

  it("says who wrote it and its revision", () => {
    expect(partFacts(part("common"))).toBe("shipped · revision 0");
    expect(partFacts(part("worker"))).toBe("shipped, edited here · revision 3");
    expect(partFacts({ ...part("merge"), owner: "workspace", revision: 2 })).toBe(
      "made here · revision 2",
    );
  });

  it("asks for a new part's id, and refuses one a part has", () => {
    expect(partIdProblem("", ["merge"])).toMatch(/^Give the part an id/u);
    expect(partIdProblem("merge", ["merge"])).toBe("A part `merge` exists already.");
    expect(partIdProblem("review-basics", ["merge"])).toBeNull();
  });
});
