import type { TodoListed } from "@overlord/api/client/types.gen";
import { followup } from "@overlord/api/testing/followups";
import { describe, expect, it } from "vitest";
import { messageRowOf, messageRows, messageStateOf } from "./rows";

function todo(patch: Partial<TodoListed> & Pick<TodoListed, "id">): TodoListed {
  return {
    band: "needs",
    channel: "slack",
    cited_ts: 1_800_000_000,
    commitment: null,
    created_ts: 1_800_000_100,
    due_ts: null,
    followups: [],
    level: "NONE",
    note: "",
    postponed_until: null,
    recorded_by: null,
    seen_ts: null,
    source: "slack",
    sources: [],
    state: "new",
    state_ts: 1_800_000_100,
    subjects: [],
    text: "",
    title: "A message",
    unseen: true,
    ...patch,
  };
}

describe("messageStateOf", () => {
  it("is answered once the todo is done or a reply follow-up went out", () => {
    expect(messageStateOf(todo({ id: "a", state: "done" }))).toBe("answered");
    const sent = [followup({ kind: "decision", state: "done" })];
    expect(messageStateOf(todo({ followups: sent, id: "b" }))).toBe("answered");
  });

  it("is not answered by a follow-up still open, or a calendar one that ran", () => {
    const open = [followup({ kind: "decision", state: "ready" })];
    const calendar = [followup({ kind: "calendar", state: "done" })];
    expect(messageStateOf(todo({ followups: open, id: "a" }))).toBe("answer");
    expect(messageStateOf(todo({ followups: calendar, id: "b" }))).toBe("answer");
  });

  it("is ignored for noise, cancelled and stale, and to answer for the rest", () => {
    for (const state of ["noise", "cancelled", "stale"]) {
      expect(messageStateOf(todo({ id: state, state: state as TodoListed["state"] }))).toBe(
        "ignored",
      );
    }
    for (const state of ["new", "postponed", "in_progress", "ask", "error"]) {
      expect(messageStateOf(todo({ id: state, state: state as TodoListed["state"] }))).toBe(
        "answer",
      );
    }
  });
});

describe("messageRowOf", () => {
  it("takes sender, thread and link from the cited message and drops the sender the text opens with", () => {
    const row = messageRowOf(
      todo({
        id: "a",
        sources: [
          {
            channel: "slack",
            chat: "#ops",
            msg_id: "m1",
            msg_ts: 1,
            permalink: "https://slack/p1",
            sender: "Anna",
          },
        ],
        text: "Anna: can you confirm?",
      }),
    );
    expect(row).toMatchObject({
      chat: "#ops",
      excerpt: "can you confirm?",
      link: "https://slack/p1",
      sender: "Anna",
    });
  });

  it("falls back to the todo's own channel and recording time when it cites nothing", () => {
    const row = messageRowOf(todo({ channel: "gmail-work", cited_ts: null, id: "a" }));
    expect(row).toMatchObject({
      channel: "gmail-work",
      link: null,
      sender: null,
      sentTs: 1_800_000_100,
    });
  });
});

describe("messageRows", () => {
  it("lists to-answer first and each state oldest message first", () => {
    const rows = messageRows([
      todo({ cited_ts: 30, id: "new-answer" }),
      todo({ cited_ts: 5, id: "answered", state: "done" }),
      todo({ cited_ts: 10, id: "old-answer" }),
      todo({ cited_ts: 1, id: "ignored", state: "noise" }),
    ]);
    expect(rows.map((r) => r.id)).toEqual(["old-answer", "new-answer", "answered", "ignored"]);
  });
});
