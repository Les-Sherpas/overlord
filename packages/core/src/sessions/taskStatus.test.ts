import type {
  BlockerJson,
  ClearsJson,
  TableTicket,
  WaitingKind,
  WaitingOn,
} from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import type { SubjectRow } from "./rows";
import type { StatusKey } from "./status";
import { statusFlash, type TaskStatusKey, taskStatusKeyOf, taskStatusOf } from "./taskStatus";
import type { WaitContext } from "./waitSentence";

const VOCAB = { ticket: { many: "tasks", one: "task" } };

const CTX: WaitContext = {
  now: Date.parse("2027-01-15T12:00:00Z"),
  titles: new Map([["db-migration", "Migrate the database"]]),
  vocab: VOCAB,
};

const SUBJECT: TableTicket = {
  all_merged: false,
  closed: null,
  created: "2027-01-15T08:00:00Z",
  id: "B",
  level: "NONE",
  links: [],
  session: "w1",
  slug: "fix-login",
  title: "Fix the login redirect",
} as unknown as TableTicket;

function row(status: StatusKey, waiting?: WaitingOn): SubjectRow {
  return {
    activity: null,
    asks: [],
    held: false,
    incident: null,
    node: null,
    state: null,
    status,
    subject: { ...SUBJECT, ...(waiting === undefined ? {} : { waiting }) },
  };
}

function wait(kind: WaitingKind, extra: Partial<WaitingOn> = {}): WaitingOn {
  return { detail: `detail of ${kind}`, kind, text: kind, ...extra };
}

function card(kind: string, clears: ClearsJson, extra: Partial<BlockerJson> = {}): BlockerJson {
  return {
    clears,
    detail: null,
    id: "B7",
    kind,
    name: kind === "wait" ? "wait-pr-merged" : kind,
    owner: null,
    probe: null,
    prose: "",
    raised: "2027-01-15T08:00:00Z",
    raised_by: "w1",
    done_button: false,
    rule: null,
    rung: 0,
    session: "w1",
    slug: "fix-login",
    target: null,
    tone: "info",
    will_not_fire: null,
    ...extra,
  } as BlockerJson;
}

const held = (c: BlockerJson) => row("between", wait("blocker", { card: c }));

describe("taskStatusKeyOf", () => {
  it("reads the session first: done, a stopped agent, a turn running", () => {
    expect(taskStatusKeyOf(row("done"))).toBe("done");
    expect(taskStatusKeyOf(row("stopped", wait("ci_running")))).toBe("stuck");
    expect(taskStatusKeyOf(row("working", wait("ci_running")))).toBe("working");
  });

  it.each<[WaitingKind, TaskStatusKey]>([
    ["unassigned", "not-started"],
    ["starting", "not-started"],
    ["queued", "not-started"],
    ["session_gone", "stuck"],
    ["ask", "you"],
    ["merge_awaits_user", "you"],
    ["dep", "task"],
    ["ci_failing", "checks-red"],
    ["ci_running", "checks"],
    ["merge_preparing", "merge"],
    ["merge_call", "merge"],
    ["merge_called", "merge"],
    ["merge_expired", "merge"],
    ["base_busy", "merge"],
    ["unknown", "idle"],
  ])("maps a ticket waiting on %s to %s", (kind, key) => {
    expect(taskStatusKeyOf(row("between", wait(kind)))).toBe(key);
    expect(taskStatusKeyOf(row("open", wait(kind)))).toBe(key);
  });

  it("maps a card by its kind, a named wait by what clears it", () => {
    expect(taskStatusKeyOf(held(card("rule", { kind: "moved-on", ref: "w1" })))).toBe("guard");
    expect(taskStatusKeyOf(held(card("parked", { kind: "hand", ref: "user" })))).toBe("parked");
    expect(taskStatusKeyOf(held(card("broken-agent", { kind: "moves", ref: "w1" })))).toBe("stuck");
    expect(taskStatusKeyOf(held(card("broken-infra", { kind: "hand", ref: null })))).toBe("stuck");
    expect(taskStatusKeyOf(held(card("wait", { kind: "checks", ref: "o/r#3" })))).toBe("checks");
    expect(taskStatusKeyOf(held(card("wait", { kind: "run", ref: "u" })))).toBe("checks");
    expect(taskStatusKeyOf(held(card("wait", { kind: "merged", ref: "o/r#306" })))).toBe("merge");
    expect(taskStatusKeyOf(held(card("wait", { kind: "outside-pr", ref: "o/r#9" })))).toBe("merge");
    expect(taskStatusKeyOf(held(card("wait", { kind: "probe", ref: "deploy-done" })))).toBe(
      "condition",
    );
    expect(taskStatusKeyOf(held(card("wait", { kind: "time", ref: "2027-01-16" })))).toBe(
      "condition",
    );
  });

  it("puts a wait only the user's upgrade ends with the user", () => {
    expect(
      taskStatusKeyOf(held(card("wait", { kind: "live", ref: "abc1234" }, { owner: "user" }))),
    ).toBe("you");
  });

  it("reads idle when overlordd sent no fact for an open ticket nobody works", () => {
    expect(taskStatusKeyOf(row("between"))).toBe("idle");
  });
});

describe("taskStatusOf's condition", () => {
  it("says a catalog merge wait as a sentence, its actor the pull request", () => {
    const status = taskStatusOf(held(card("wait", { kind: "merged", ref: "o/r#306" })), CTX);
    expect(status.condition).toMatchObject({ actor: "pr", stuck: null, ticket: null });
    expect(status.condition?.text).toMatch(/^Waits for PR #306 on .+ to merge$/);
    expect(status.detail).toBe("detail of blocker");
  });

  it("names a custom script with its description as the hint", () => {
    const probe = {
      args: {},
      broken: false,
      checks: 2,
      description: "the staging deploy reports green",
      name: "staging-green",
      next: null,
      reasons: null,
      review: "accepted",
      script: "#!/bin/sh\nexit 0",
      title: "the staging deploy is green",
    } as BlockerJson["probe"];
    const status = taskStatusOf(
      held(card("wait", { kind: "probe", ref: "staging-green" }, { probe })),
      CTX,
    );
    expect(status.condition).toEqual({
      actor: "other",
      hint: "the staging deploy reports green",
      stuck: null,
      text: "Waits until the staging deploy is green",
      ticket: null,
    });
  });

  it("says a session-turn wait that cannot fire will not fire, as its own warning line", () => {
    const probe = {
      args: { session: "Bob" },
      broken: false,
      checks: 1,
      description: "",
      name: "session-turn-started",
      next: null,
      reasons: null,
      review: "catalog",
      script: "",
      title: "",
    } as BlockerJson["probe"];
    const status = taskStatusOf(
      held(
        card(
          "wait",
          { kind: "probe", ref: "session-turn-started" },
          { probe, will_not_fire: "Bob is idle" },
        ),
      ),
      CTX,
    );
    expect(status.condition).toMatchObject({
      actor: "session",
      stuck: "will not fire: Bob is idle",
      text: "Waits for Bob's session to start a turn",
    });
  });

  it("links the ticket a dependency or a task card waits behind, by its title", () => {
    expect(
      taskStatusOf(row("between", wait("dep", { ticket: "db-migration" })), CTX).condition,
    ).toMatchObject({
      actor: "task",
      text: "Waits for task “Migrate the database” to close",
      ticket: "db-migration",
    });
    const status = taskStatusOf(held(card("wait", { kind: "task", ref: "api-v2" })), CTX);
    expect(status.condition?.ticket).toBe("api-v2");
  });

  it("says a parked card's written wait as a wait on the user", () => {
    const status = taskStatusOf(
      held(card("parked", { kind: "hand", ref: "user" }, { prose: "Loup signs the DPA" })),
      CTX,
    );
    expect(status.key).toBe("parked");
    expect(status.condition).toMatchObject({
      actor: "you",
      text: "Waits for you: Loup signs the DPA",
      ticket: null,
    });
  });

  it("has none while the ticket is worked or done, and the fact's sentence while it waits", () => {
    expect(taskStatusOf(row("working", wait("ci_running")), CTX).condition).toBeNull();
    expect(taskStatusOf(row("done"), CTX)).toEqual({
      condition: null,
      detail: null,
      key: "done",
    });
    expect(taskStatusOf(row("between", wait("ci_running")), CTX).condition?.text).toBe(
      "Waits for checks on its PR to finish",
    );
  });
});

describe("statusFlash", () => {
  it("flashes a fault red, a call on the owner amber, a working session green", () => {
    expect(statusFlash("checks-red")).toBe("destructive");
    expect(statusFlash("you")).toBe("warn");
    expect(statusFlash("working")).toBe("ok");
    expect(statusFlash("merge")).toBe("outline");
  });
});
