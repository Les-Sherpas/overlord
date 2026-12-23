import type {
  BlockerJson,
  ClearsJson,
  LinkChecks,
  TableTicket,
  TaskLink,
  WaitingKind,
  WaitingOn,
} from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { spanTwo } from "../time";
import { type WaitContext, waitContextOf, waitSentence } from "./waitSentence";

const NOW = Date.parse("2027-01-15T12:00:00Z");
const NO_CHECKS: LinkChecks = { fail: [], head: null, ignored: 0, pass: 0, pending: 0, runs: [] };

function link(over: Partial<TaskLink> = {}): TaskLink {
  return {
    base: "main",
    branch: "feat/x",
    checks: NO_CHECKS,
    link: 1,
    merge_sha: null,
    pr: 30,
    repo: "les-sherpas/oh-my-pi",
    self_review: null,
    slot: null,
    slot_state: null,
    state: "open",
    trunk: [],
    url: null,
    ...over,
  };
}

/** A ticket as the page gets it: its links and the session holding it, the rest unread by a sentence. */
function ticket(links: readonly TaskLink[] = [], session: string | null = "Bob"): TableTicket {
  return { links, session, slug: "fix-login", title: "Fix the login" } as unknown as TableTicket;
}

const CTX: WaitContext = {
  now: NOW,
  titles: new Map([["vault-node", "Run the vault on the Mac node"]]),
  vocab: {},
};

function card(clears: ClearsJson, extra: Partial<BlockerJson> = {}): WaitingOn {
  return {
    card: {
      clears,
      detail: null,
      done_button: false,
      id: "B931",
      kind: "wait",
      name: "wait",
      owner: null,
      probe: null,
      prose: "",
      raised: "2027-01-15T11:54:00Z",
      raised_by: "Bob",
      rule: null,
      rung: 0,
      session: "Bob",
      slug: "x",
      target: null,
      tone: "info",
      ...extra,
    } as BlockerJson,
    detail: "",
    kind: "blocker",
    text: "wait",
  };
}

function fact(kind: WaitingKind, extra: Partial<WaitingOn> = {}): WaitingOn {
  return { detail: `detail of ${kind}`, kind, text: kind, ...extra };
}

const PROBE = {
  args: {},
  broken: false,
  checks: 3,
  description: "",
  name: "",
  next: null,
  reasons: null,
  review: "catalog",
  script: "",
  title: "",
};

describe("a wait as one sentence", () => {
  it("shows a Slack wait and its source availability without treating it as a manual hold", () => {
    const prose = "Waits for a Slack reply from USENDER in TEXAMPLE/CEXAMPLE";
    const detail = "Slack reply wait unavailable: no connected authorized source for this target.";
    const wait = card({ kind: "slack-reply", ref: null }, { prose, detail });
    expect(waitSentence(ticket(), wait, CTX)).toMatchObject({
      actor: "other",
      text: prose,
      hint: detail,
    });
  });

  it("names a ticket-closed wait's ticket by its title, linked by its slug", () => {
    const wait = card(
      { kind: "probe", ref: "ticket-closed" },
      { probe: { ...PROBE, args: { ticket: "vault-node" }, name: "ticket-closed" } },
    );
    expect(waitSentence(ticket(), wait, CTX)).toMatchObject({
      actor: "task",
      stuck: null,
      text: "Waits for task “Run the vault on the Mac node” to close",
      ticket: "vault-node",
    });
  });

  it("names a merge wait's pull request by number and repository, with its checks while they run", () => {
    const checks = { ...NO_CHECKS, pass: 5, pending: 1 };
    expect(
      waitSentence(
        ticket([link({ checks })]),
        card({ kind: "merged", ref: "Les-Sherpas/oh-my-pi#30" }),
        CTX,
      ),
    ).toMatchObject({
      actor: "pr",
      stuck: null,
      text: "Waits for PR #30 on oh-my-pi to merge (checks 5/6)",
    });
  });

  it("warns that a merge wait will not fire once its pull request closed without merging", () => {
    const s = waitSentence(
      ticket([link({ pr: 412, repo: "les-sherpas/front", state: "closed" })]),
      card({ kind: "merged", ref: "les-sherpas/front#412" }),
      CTX,
    );
    expect(s.text).toBe("Waits for PR #412 on front to merge");
    expect(s.stuck).toBe("will not fire: #412 was closed without merging");
  });

  it("says what a timeout is for and how long is left, counted from when its card was raised", () => {
    expect(waitSentence(ticket(), card({ kind: "time", ref: "20m" }), CTX)).toMatchObject({
      actor: "timer",
      text: "Waits 20m, then its session looks again (14m left)",
    });
  });

  it("says a timeout already past is due now, never a negative time", () => {
    const past = card({ kind: "time", ref: "10m" }, { raised: "2027-01-15T11:00:00Z" });
    expect(waitSentence(ticket(), past, CTX).text).toBe(
      "Waits 10m, then its session looks again (due now)",
    );
  });

  it("names another task by its title, linked by its slug", () => {
    expect(waitSentence(ticket(), card({ kind: "task", ref: "vault-node" }), CTX)).toMatchObject({
      actor: "task",
      text: "Waits for task “Run the vault on the Mac node” to close",
      ticket: "vault-node",
    });
    expect(waitSentence(ticket(), fact("dep", { ticket: "gone-task" }), CTX).text).toBe(
      "Waits for task “gone-task” to close",
    );
  });

  it("puts a wait the user must end on the user, an upgrade included", () => {
    const live = card({ kind: "live", ref: "8ff85e8deadbeef" }, { owner: "user" });
    expect(waitSentence(ticket(), live, CTX)).toMatchObject({
      actor: "you",
      text: "Waits for you: upgrade overlord so 8ff85e8 goes live",
    });
    expect(waitSentence(ticket(), fact("ask"), CTX)).toMatchObject({
      actor: "you",
      text: "Waits for you: answer its session's question",
    });
    const parked = card(
      { kind: "hand", ref: "user" },
      { kind: "parked", owner: "user", prose: "sign the DPA" },
    );
    expect(waitSentence(ticket(), parked, CTX)).toMatchObject({
      actor: "you",
      text: "Waits for you: sign the DPA",
    });
  });

  it("says a custom probe by its title, its description as the hint", () => {
    const wait = card(
      { kind: "probe", ref: "staging-green" },
      {
        probe: {
          ...PROBE,
          description: "The staging deploy reports green on /health.",
          name: "staging-green",
          title: "The staging deploy is green",
        },
      },
    );
    expect(waitSentence(ticket(), wait, CTX)).toMatchObject({
      actor: "other",
      hint: "The staging deploy reports green on /health.",
      text: "Waits until the staging deploy is green",
    });
  });

  it("says CI running on the ticket's newest open pull request, not one that closed", () => {
    const links = [
      link({ checks: { ...NO_CHECKS, pending: 4 }, link: 2, pr: 41, state: "closed" }),
      link({ checks: { ...NO_CHECKS, pass: 3, pending: 3 }, link: 1, pr: 40 }),
    ];
    expect(waitSentence(ticket(links), fact("ci_running"), CTX).text).toBe(
      "Waits for checks on PR #40 on oh-my-pi to finish (checks 3/6)",
    );
  });

  it("names the waiting task's title in the page context, a slug without one", () => {
    const rows = [{ subject: { slug: "vault-node", title: "Run the vault" } }];
    expect(waitContextOf(rows, {}, NOW).titles.get("vault-node")).toBe("Run the vault");
  });
});

describe("spanTwo", () => {
  it.each([
    [40_000, "40s"],
    [14 * 60_000 + 30_000, "14m"],
    [(5 * 60 + 34) * 60_000, "5h 34m"],
    [3 * 3_600_000, "3h"],
    [(2 * 24 + 3) * 3_600_000, "2d 3h"],
  ])("reads %i ms as %s", (ms, text) => {
    expect(spanTwo(ms)).toBe(text);
  });
});
