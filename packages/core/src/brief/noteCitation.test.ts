import type { PinView } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { toPending } from "../chat/cite";
import { isNoteQueued, noteCitation, noteQueueKey, queuedKeys } from "./noteCitation";

const bare: PinView = {
  cmd: null,
  created: null,
  expires: null,
  id: "H",
  kind: "note",
  level: "NONE",
  links: [],
  path: null,
  source: null,
  text: "",
  title: "Freeze deploys until Friday",
  until: null,
};

describe("noteCitation", () => {
  it("is the note's title alone, under its id and level, when it has nothing else", () => {
    expect(noteCitation(bare)).toEqual({
      excerpt: "Freeze deploys until Friday",
      source: { id: "H", kind: "note", level: "NONE" },
    });
  });

  it("puts the body under the title, before the details", () => {
    expect(
      noteCitation({ ...bare, cmd: "just go", text: "- why: the window closes" }).excerpt,
    ).toBe("Freeze deploys until Friday\n- why: the window closes\n\nCommand: just go");
  });

  it("lists the command, each link, what clears the note and when it expires under its text", () => {
    const pin: PinView = {
      ...bare,
      cmd: "overlord upgrade",
      expires: "2027-01-22T08:00:07Z",
      level: "HIGH",
      links: ["https://example.com/a", "https://example.com/b"],
      until: { kind: "pr", ref: "Les-Sherpas/overlord#687" },
    };
    expect(noteCitation(pin).excerpt.split("\n")).toEqual([
      "Freeze deploys until Friday",
      "",
      "Command: overlord upgrade",
      "Link: https://example.com/a",
      "Link: https://example.com/b",
      "Clears when: pull request Les-Sherpas/overlord#687 lands",
      "Expires: 2027-01-22T08:00:07Z",
    ]);
    expect(noteCitation(pin).source).toEqual({ id: "H", kind: "note", level: "HIGH" });
  });

  it.each([
    { kind: "ticket", words: "ticket fix-login closes" },
    { kind: "todo", words: "todo T12 closes" },
  ] as const)("says a $kind end in its own words", ({ kind, words }) => {
    const until = { kind, ref: kind === "ticket" ? "fix-login" : "T12" };
    expect(noteCitation({ ...bare, until }).excerpt).toBe(
      `Freeze deploys until Friday\n\nClears when: ${words}`,
    );
  });

  it("keeps an id or level with a space readable by the marker line", () => {
    expect(noteCitation({ ...bare, id: "a b", level: "very high" }).source).toEqual({
      id: "a_b",
      kind: "note",
      level: "very_high",
    });
  });
});

describe("a note's queue key", () => {
  it("tells whether a citation of the note waits, among the composer's", () => {
    const waiting = queuedKeys([
      { ...toPending(noteCitation(bare)), queueKey: noteQueueKey(bare) },
      toPending(noteCitation({ ...bare, id: "Z" })),
    ]);
    expect(waiting).toEqual(["note:H"]);
    expect(isNoteQueued(new Set(waiting), bare)).toBe(true);
    expect(isNoteQueued(new Set(waiting), { id: "Z" })).toBe(false);
  });
});
