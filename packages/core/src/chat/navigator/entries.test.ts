import type { TranscriptEntry } from "@overlord/api/events";
import { describe, expect, it } from "vitest";
import { navKind, outlineOf, plainText, shortTitle, TITLE_MAX, titleRefs } from "./entries";
import { outlineOfEntries, sampleEntries, turnsOfEntries } from "./sample";

function said(role: TranscriptEntry["role"], text: string): TranscriptEntry {
  return { at: 1, id: "e", key: `${role}:1`, role, text, ts: null };
}

describe("what a message is", () => {
  it("tells the user's question from their statement by its question mark", () => {
    expect(navKind(said("user", "Is the minimap done?"))).toBe("question");
    expect(navKind(said("user", "A model, please."))).toBe("user");
  });

  it("reads the protocol lines the sessions write at the start of a line", () => {
    expect(navKind(said("assistant", "Looking.\n\nQUESTION: which one?"))).toBe("ask");
    expect(navKind(said("assistant", "BLOCKED: no token"))).toBe("problem");
    expect(navKind(said("assistant", "USER: the report is ready"))).toBe("done");
  });

  it("reads how a reply opens, and calls any other reply an update", () => {
    expect(navKind(said("assistant", "Decision: use the cheap model."))).toBe("decision");
    expect(navKind(said("assistant", "**Error:** the gate failed."))).toBe("problem");
    expect(navKind(said("assistant", "Merged in #747."))).toBe("done");
    expect(navKind(said("assistant", "Reading the settings page."))).toBe("update");
    // A word that only starts like a cue is no cue.
    expect(navKind(said("assistant", "Decisions are cached per message."))).toBe("update");
  });

  it("calls an ask's card an ask, a ticket card done and a notice a problem", () => {
    expect(navKind(said("ask", "<form></form>"))).toBe("ask");
    expect(navKind(said("card", ""))).toBe("done");
    expect(navKind(said("notice", "aborted"))).toBe("problem");
  });

  it("calls another agent's IRC message an update, a minor row that opens no section and no line", () => {
    expect(navKind(said("irc", "QUESTION: which one?"))).toBe("update");
    const irc = said("irc", "QUESTION: which one?");
    const outline = outlineOf(
      [{ kind: "one", row: { entry: irc, key: "irc:1", kind: "message" } }],
      () => false,
    );
    expect(outline.sections.map((s) => s.title)).toEqual(["Start"]);
    expect(outline.lines.map((l) => l.level)).toEqual([0]);
    expect(outline.marks.map((m) => m.kind)).toEqual(["update"]);
  });
});

describe("a fallback title", () => {
  it("is the first sentence without markdown, links or chips", () => {
    expect(shortTitle("**Plan approved.** Coding starts now.")).toBe("Plan approved");
    expect(shortTitle("See [the plan](https://x.test/p) first. Then go.")).toBe(
      "See the plan first",
    );
    expect(shortTitle("\u2003\u2060ticket-card is ready")).toBe("ticket-card is ready");
    expect(shortTitle("QUESTION: titles by model?")).toBe("titles by model?");
  });

  it("is cut on a word, with an ellipsis, at the limit", () => {
    const title = shortTitle(
      "Approve the chat navigator plan with model written titles and a minimap please",
    );
    expect([...title].length).toBeLessThanOrEqual(TITLE_MAX);
    expect(title.endsWith("…")).toBe(true);
    expect(title).not.toMatch(/\s…$/u);
  });

  it("drops a code block and keeps the words around it", () => {
    expect(plainText("Run:\n```sh\nrm -rf /\n```\nthen stop")).toBe("Run: then stop");
  });
});

describe("an entry's title in the outline", () => {
  const titles = (...entries: TranscriptEntry[]) =>
    outlineOfEntries(entries).lines.map((l) => l.title);

  it("is the words of a message of the user's, led by the skill they ran", () => {
    expect(titles({ ...said("user", "check the queue"), skill: "plan" })).toEqual([
      "/plan check the queue",
    ]);
    expect(titles(said("user", "check the queue"))).toEqual(["check the queue"]);
  });

  it("is Image for a message of the user's that is only a picture", () => {
    expect(titles(said("user", ""))).toEqual(["Image"]);
  });

  it("is a ticket card's kind and tickets", () => {
    const card = (kind: "live" | "merged" | "ready" | "upgrade") => ({
      ...said("card", ""),
      card: { kind, slugs: ["a", "b"] },
    });
    expect(titles(said("user", "go"), card("merged")).slice(1)).toEqual(["Merged: a, b"]);
    expect(titles(said("user", "go"), card("live")).slice(1)).toEqual(["Live: a, b"]);
    expect(titles(said("user", "go"), card("ready")).slice(1)).toEqual(["Ready: a, b"]);
    expect(titles(said("user", "go"), card("upgrade")).slice(1)).toEqual(["Upgrade: a, b"]);
  });

  it("is the role when a message has no words", () => {
    expect(titles(said("user", "go"), said("notice", "")).slice(1)).toEqual(["notice"]);
  });

  it("is the first sentence of any other message that matters", () => {
    expect(titles(said("user", "go"), said("notice", "aborted. try again")).slice(1)).toEqual([
      "aborted",
    ]);
  });
});

describe("the outline of a session", () => {
  const outline = outlineOfEntries(sampleEntries());

  it("opens a section at the user's every message, the session's first words before them under Start", () => {
    expect(outline.sections.map((s) => [s.kind, s.title])).toEqual([
      ["update", "Start"],
      ["question", "Can we have a table of contents of the…"],
      ["user", "A model"],
      ["question", "Is the minimap done?"],
    ]);
  });

  it("lists only the moments that matter under their section, and marks every row", () => {
    expect(outline.lines.filter((l) => l.level === 1).map((l) => [l.section, l.kind])).toEqual([
      [1, "ask"],
      [2, "decision"],
      [2, "problem"],
      [3, "done"],
      [3, "done"],
    ]);
    expect(outline.marks).toHaveLength(sampleEntries().length);
    expect(outline.marks.filter((m) => m.kind === "update")).toHaveLength(3);
  });

  it("asks a model for each line that is a message once, whatever kind it is", () => {
    const refs = titleRefs(outline.lines, new Set());
    expect(new Set(refs.map((r) => `${r.role}|${r.key}`)).size).toBe(refs.length);
    // Every line but the invented "Start" is a message a model can title.
    expect(refs.length).toBe(outline.lines.length - 1);
  });

  it("waits for a streaming message to be persisted before asking for its title", () => {
    const last = outline.lines.at(-1)?.ref;
    expect(last).toBeTruthy();
    const refs = titleRefs(outline.lines, new Set([last?.key ?? ""]));
    expect(refs.map((r) => r.key)).not.toContain(last?.key);
    expect(refs.length).toBe(outline.lines.length - 2);
  });

  it("leaves out a message of the user's the conversation draws nothing for", () => {
    const entries = sampleEntries();
    const turns = turnsOfEntries(entries);
    const answer = entries[4];
    const hidden = outlineOf(turns, (e) => e === answer);
    expect(hidden.sections.map((s) => s.title)).not.toContain("A model");
    // What followed it belongs to the section before it.
    const decision = hidden.lines.find((l) => l.kind === "decision");
    expect(decision?.section).toBe(1);
  });
});
