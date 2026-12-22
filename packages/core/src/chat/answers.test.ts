import type { TranscriptEntry } from "@overlord/api/events";
import { describe, expect, it } from "vitest";
import { answeredCall, answerWords, revisedLenses } from "./answers";
import { asksTheOwner } from "./fold";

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
  '[ask k1] The user answered your ask:\n- A. How the lead asks: Async\n- C. Who may ask: The lead, “and workers”\n\n```json\n{\n  "a": "async"\n}\n```';
const DISMISSED =
  "[ask k2] The user dismissed your ask without answering it. Don't ask it again unless something changed.";

function lens(call: string, id = "tasks"): TranscriptEntry {
  return {
    at: 1,
    call: { id: call, name: "mcp__overlord_lens_set" },
    id: "c",
    key: "c:1",
    lens: { id, title: "Tasks v2" },
    role: "lens",
    text: "Tasks v2",
    ts: null,
  };
}

const CLICKED = '[ask c1] Card "Tasks v2": the user chose "Ship it" (ship).';
const CLICKED_WITH_NOTE =
  '[ask c2] Card "Tasks v2": the user chose "Wait" (wait).\nTheir note: after the demo\nand the lunch';
const CARD_DISMISSED =
  '[ask c3] the user dismissed your card "Tasks v2" without choosing. Don\'t raise it again unless something changed.';

describe("answerWords", () => {
  it("says a card's click with its title, and its note", () => {
    expect(answerWords(CLICKED)).toBe('Answered your ask:\n- Tasks v2: chose "Ship it"');
    expect(answerWords(CLICKED_WITH_NOTE)).toBe(
      'Answered your ask:\n- Tasks v2: chose "Wait"\n- Note: after the demo\nand the lunch',
    );
  });

  it("says a dismissal of an ask, card, or question, with its title when named", () => {
    expect(answerWords(DISMISSED)).toBe("Dismissed your ask without answering it.");
    expect(answerWords(CARD_DISMISSED)).toBe('Dismissed your card "Tasks v2" without choosing.');
    expect(
      answerWords(
        '[ask ready] the user dismissed your question "Ready?" without answering it. Don\'t ask it again unless something changed.',
      ),
    ).toBe('Dismissed your question "Ready?" without answering it.');
  });

  it("displays an answer even if the question title contains dismissal wording", () => {
    const text =
      '[ask follow-up] the user answered "Who dismissed your ask without answering it?":\n- None of us.\n\n```json\n{}\n```';
    expect(answeredCall(text)).toBe("follow-up");
    expect(answerWords(text)).toBe(
      'Answered "Who dismissed your ask without answering it?":\n- None of us.',
    );
  });

  it("says a form's answer lines without its data", () => {
    expect(answerWords(ANSWERED)).toBe(
      "Answered your ask:\n- A. How the lead asks: Async\n- C. Who may ask: The lead, “and workers”",
    );
  });

  it("leaves any other message of the user's as it is", () => {
    expect(answerWords("hi")).toBeNull();
  });
});

describe("answeredCall", () => {
  it("names the call a message answers, and none for any other", () => {
    expect(answeredCall(ANSWERED)).toBe("k1");
    expect(answeredCall("[ask] hi")).toBeNull();
    expect(answeredCall("ask k1 hi")).toBeNull();
  });
});

describe("revisedLenses", () => {
  it("a lens set again with its id revises the earlier one, whatever its call", () => {
    expect([...revisedLenses([lens("c1"), lens("c3", "notes"), lens("c2")])]).toEqual(["c1"]);
  });
});

describe("asksTheOwner", () => {
  it("is an ask form only: a lens with buttons is drawn in the chat, a message is not a question", () => {
    expect(asksTheOwner(ask("k1"))).toBe(true);
    expect(asksTheOwner(lens("c1"))).toBe(false);
    expect(asksTheOwner(user("hi"))).toBe(false);
  });
});
