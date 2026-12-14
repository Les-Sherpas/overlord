import type { TranscriptEntry } from "@overlord/api/events";
import { describe, expect, it } from "vitest";
import { answeredCall, onCard, outcomesOf, unplacedAsks } from "./answers";

function ask(call: string): TranscriptEntry {
  return {
    at: 1,
    call: { id: call, name: "ask" },
    id: "a",
    key: "a:1",
    role: "ask",
    text: "<form/>",
    ts: null,
  };
}

function user(text: string): TranscriptEntry {
  return { at: 2, id: "u", key: "u:2", role: "user", text, ts: null };
}

// The messages overlordd sends the main session (`tool_answer_text` in `crates/overlord/src/store/asks.rs`).
const ANSWERED =
  '[ask k1] The user answered your ask:\n- A. How the lead asks: Async\n- C. Who may ask: The lead, “and reviewers”\n\n```json\n{\n  "a": "async"\n}\n```';
const DISMISSED =
  "[ask k2] The user dismissed your ask without answering it. Don't ask it again unless something changed.";

describe("outcomesOf", () => {
  it("reads each ask's answer lines, or its dismissal, from the message that answers it", () => {
    const { answers } = outcomesOf([ask("k1"), ask("k2"), user(ANSWERED), user(DISMISSED)]);
    expect(answers.get("k1")).toEqual({
      kind: "answered",
      lines: ["A. How the lead asks: Async", "C. Who may ask: The lead, “and reviewers”"],
    });
    expect(answers.get("k2")).toEqual({ kind: "dismissed" });
    expect([...outcomesOf([ask("k1")]).asked]).toEqual(["k1"]);
  });

  it("an ask with no answer is followed once the user wrote after it, and not before", () => {
    expect(outcomesOf([ask("k1")]).followed.has("k1")).toBe(false);
    const later = outcomesOf([ask("k1"), user("something else")]);
    expect(later.followed.has("k1")).toBe(true);
    expect(later.answers.has("k1")).toBe(false);
  });

  it("an ask is superseded once a later ask follows it, the newest never", () => {
    const { superseded } = outcomesOf([ask("k1"), user("hi"), ask("k2"), ask("k3")]);
    expect([...superseded].sort()).toEqual(["k1", "k2"]);
    expect(outcomesOf([ask("k1"), user("hi")]).superseded.size).toBe(0);
  });

  it("an answer that answers nothing drawn still reads, and the first answer wins", () => {
    const { answers } = outcomesOf([user(DISMISSED), user(DISMISSED.replace("dismissed", "x"))]);
    expect(answers.get("k2")).toEqual({ kind: "dismissed" });
  });

  it("names the call a message answers, and none for any other", () => {
    expect(answeredCall(ANSWERED)).toBe("k1");
    expect(answeredCall("[ask] hi")).toBeNull();
    expect(answeredCall("ask k1 hi")).toBeNull();
  });
});

describe("onCard", () => {
  it("leaves an answer the user sent between turns to its card, and draws one steered into a running turn", () => {
    const between = user(ANSWERED);
    const steered: TranscriptEntry = { ...user(ANSWERED), steering: true };
    const outcomes = outcomesOf([ask("k1"), steered]);
    expect(onCard(between, outcomes)).toBe(true);
    expect(onCard(steered, outcomes)).toBe(false);
    expect(onCard(user("hi"), outcomes)).toBe(false);
    expect(onCard(user(DISMISSED), outcomes)).toBe(false);
  });
});

describe("unplacedAsks", () => {
  it("keeps the asks no drawn card answers: a form with no call, or a call the transcript does not hold", () => {
    const form = { call: null, html: "<form/>", id: 1, session: "Ann" };
    const drawn = { ...form, call: "k1", id: 2 };
    const lost = { ...form, call: "k9", id: 3 };
    expect(unplacedAsks([form, drawn, lost], [ask("k1")]).map((a) => a.id)).toEqual([1, 3]);
    expect(unplacedAsks([], [ask("k1")])).toEqual([]);
  });
});
