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

  it("is ignored once in the closed band unanswered, whatever the state, and to answer in the open bands", () => {
    for (const state of ["noise", "cancelled", "stale", "postponed", "archived-by-a-newer-vigie"]) {
      const closed = todo({ band: "closed", id: state, state: state as TodoListed["state"] });
      expect(messageStateOf(closed)).toBe("ignored");
    }
    for (const band of ["needs", "hand", "later"] as const) {
      expect(messageStateOf(todo({ band, id: band, state: "in_progress" }))).toBe("answer");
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

  it("keeps the text whole when the sender is only the start of its first word, and drops an empty sender", () => {
    const cite = (sender: string) => ({
      channel: "slack",
      chat: null,
      msg_id: "m",
      msg_ts: 1,
      permalink: null,
      sender,
    });
    expect(messageRowOf(todo({ id: "a", sources: [cite("Ann")], text: "Anna: hi" })).excerpt).toBe(
      "Anna: hi",
    );
    expect(messageRowOf(todo({ id: "b", sources: [cite("")], text: "hi" })).sender).toBeNull();
  });

  it("links the cited message itself, and never a link that is not http(s)", () => {
    const cite = (sender: string | null, permalink: string | null) => ({
      channel: "slack",
      chat: null,
      msg_id: "m",
      msg_ts: 1,
      permalink,
      sender,
    });
    const both = todo({
      id: "a",
      sources: [cite(null, "https://other"), cite("Anna", "https://anna")],
    });
    expect(messageRowOf(both).link).toBe("https://anna");
    const unsafe = todo({ id: "b", sources: [cite("Anna", "javascript:alert(1)")] });
    expect(messageRowOf(unsafe).link).toBeNull();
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
      todo({ band: "closed", cited_ts: 5, id: "answered", state: "done" }),
      todo({ cited_ts: 10, id: "old-answer" }),
      todo({ band: "closed", cited_ts: 1, id: "ignored", state: "noise" }),
    ]);
    expect(rows.map((r) => r.id)).toEqual(["old-answer", "new-answer", "answered", "ignored"]);
  });
});
