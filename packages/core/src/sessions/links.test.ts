import type { LinkChecks, TaskLink } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { ciOf, linkChip, linkDetail, linksSortValue } from "./links";

const NO_CHECKS: LinkChecks = { fail: [], head: null, ignored: 0, pass: 0, pending: 0, runs: [] };

function link(over: Partial<TaskLink> = {}): TaskLink {
  return {
    base: "main",
    branch: "feat/login",
    checks: NO_CHECKS,
    link: 1,
    merge_sha: null,
    pr: 1077,
    repo: "les-sherpas/overlord",
    self_review: null,
    slot: null,
    slot_state: null,
    state: "open",
    url: "https://github.com/les-sherpas/overlord/pull/1077",
    ...over,
  };
}

const SELF_REVIEW: NonNullable<TaskLink["self_review"]> = {
  findings: 2,
  session: "FlimsyCarson",
  sha: "abc1234def5678abc1234def5678abc1234def56",
  summary: "Fixed both; left a nit in the docs.",
  tool: "omp-review",
  ts: 1_700_000_000,
};

const FAILED = { log: null, name: "ci/woodpecker", step: null, url: "https://ci/1" };

describe("a link's CI verdict", () => {
  it("is pending while a check runs and none failed", () => {
    expect(ciOf({ ...NO_CHECKS, pass: 9, pending: 1 })).toBe("pending");
  });

  it("is passed once checks passed and none runs or failed, and none with nothing read", () => {
    expect(ciOf({ ...NO_CHECKS, pass: 3 })).toBe("pass");
    expect(ciOf({ ...NO_CHECKS, ignored: 2 })).toBe("none");
  });
});

describe("a link that ended without merging", () => {
  const PENDING_CHECKS: LinkChecks = { ...NO_CHECKS, pending: 11 };

  it("draws no CI dot, says it is closed, and leaves its never-run checks out of its words", () => {
    const chip = linkChip(link({ checks: PENDING_CHECKS, state: "closed" }));
    expect(chip.ci).toBe("none");
    expect(chip.ended).toBe("closed");
    expect(chip.words).toBe("overlord #1077 closed without merging");
  });

  it("keeps an open link's CI dot beside it", () => {
    const chip = linkChip(link({ checks: PENDING_CHECKS }));
    expect(chip.ci).toBe("pending");
    expect(chip.ended).toBeNull();
  });

  it("lists no failed check and no CI progress for it in the panel", () => {
    const detail = linkDetail(link({ checks: { ...NO_CHECKS, fail: [FAILED] }, state: "closed" }));
    expect(detail.endedUnmerged).toBe(true);
    expect(detail.failed).toEqual([]);
    expect(detail.ci).toBe("CI not counted: it will not merge");
  });
});

describe("a PR column chip", () => {
  it("names the repository by its short name and the pull request by its number, linked", () => {
    const chip = linkChip(link());
    expect(chip).toMatchObject({
      label: "#1077",
      repo: "overlord",
      slot: null,
      url: "https://github.com/les-sherpas/overlord/pull/1077",
    });
    expect(chip.words).toBe("overlord #1077 open");
  });

  it("names a pending link by its branch, and by `pending` when no branch was read", () => {
    expect(linkChip(link({ pr: null, state: "pending", url: null })).words).toBe(
      "overlord feat/login no pull request yet",
    );
    expect(linkChip(link({ branch: "", pr: null, state: "pending" })).label).toBe("pending");
  });

  it("says its slot, its self-review and its CI in its tooltip", () => {
    const chip = linkChip(
      link({
        checks: { ...NO_CHECKS, fail: [FAILED], pass: 12, pending: 1 },
        self_review: SELF_REVIEW,
        slot: 86,
        slot_state: "expired",
      }),
    );
    expect(chip.slot).toBe("#86");
    expect(chip.ci).toBe("fail");
    expect(chip.words).toBe(
      "overlord #1077 open · merge slot #86 call expired, waiting to be called again · self-review: 2 open · CI 12 passed, 1 pending, 1 failed",
    );
  });

  it("reads a pull request closed without merging, and a slot state it does not know as live", () => {
    expect(linkChip(link({ state: "closed" })).words).toBe("overlord #1077 closed without merging");
    expect(linkChip(link({ slot: 4, slot_state: "someday" as TaskLink["slot_state"] })).words).toBe(
      "overlord #1077 open · merge slot #4 live · no self-review",
    );
  });
});

describe("the PR column's sort", () => {
  it("gives a task with no link no value, so it sorts last", () => {
    expect(linksSortValue([])).toBeUndefined();
  });

  it("sorts a task by its least advanced link, then by that link's number", () => {
    const tasks = {
      merged: [link({ pr: 5, state: "merged" })],
      mixed: [link({ pr: 3, state: "merged" }), link({ pr: 2000, state: "open" })],
      open: [link({ pr: 12, state: "open" })],
      pending: [link({ pr: null, slot: 40, state: "pending" })],
      closed: [link({ pr: 9, state: "closed" })],
    };
    const order = Object.entries(tasks)
      .toSorted(([, a], [, b]) => (linksSortValue(a) ?? 0) - (linksSortValue(b) ?? 0))
      .map(([name]) => name);
    expect(order).toEqual(["pending", "open", "mixed", "closed", "merged"]);
  });
});

describe("a link in the ticket panel", () => {
  it("lists its state, target, slot, self-review and counts in words", () => {
    expect(
      linkDetail(
        link({
          checks: { ...NO_CHECKS, ignored: 2, pass: 12, pending: 1 },
          self_review: SELF_REVIEW,
          slot: 86,
          slot_state: "ready",
        }),
      ),
    ).toEqual({
      ci: "CI 12 passed · 1 pending · 2 ignored",
      endedUnmerged: false,
      failed: [],
      key: 1,
      selfReview: "self-review: 2 open",
      selfReviewTitle: "omp-review on abc1234: Fixed both; left a nit in the docs.",
      slot: "Merge slot #86 granted, ready to merge",
      slotNumber: "#86",
      slotState: "granted, ready to merge",
      state: "open",
      target: "les-sherpas/overlord into main",
      title: "overlord #1077",
      url: "https://github.com/les-sherpas/overlord/pull/1077",
    });
  });

  it("says no check was read yet, and has no slot or self-review while none is known", () => {
    expect(linkDetail(link())).toMatchObject({
      ci: "No checks read yet",
      selfReview: null,
      selfReviewTitle: null,
      slot: null,
      slotNumber: null,
      slotState: null,
    });
  });

  it("says a slot's head has no self-review yet", () => {
    expect(linkDetail(link({ slot: 86 })).selfReview).toBe("no self-review");
    expect(linkChip(link({ slot: 86 })).words).toContain("no self-review");
  });

  it("lists every failed check with its step and its log, a check without a page unlinked", () => {
    const detail = linkDetail(
      link({
        checks: {
          ...NO_CHECKS,
          fail: [
            {
              log: "error[E0308]: mismatched types\n",
              name: "ci/woodpecker/push",
              step: "linux-rust/test",
              url: "https://ci/9",
            },
            { log: "  ", name: "lint", step: "", url: "" },
          ],
        },
      }),
    );
    expect(detail.ci).toBe("CI 2 failed");
    expect(detail.failed).toEqual([
      {
        log: "error[E0308]: mismatched types",
        name: "ci/woodpecker/push",
        step: "linux-rust/test",
        url: "https://ci/9",
      },
      { log: null, name: "lint", step: null, url: null },
    ]);
  });
});
