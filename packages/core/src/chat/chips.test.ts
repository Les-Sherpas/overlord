import { describe, expect, it } from "vitest";
import {
  adoptLabels,
  type Catalog,
  type Chip,
  chipHint,
  chipLabel,
  chipSpoken,
  editRefs,
  fromWire,
  nextPromotion,
  parseChips,
  type RefRange,
  SPACER,
  scanTokens,
  snapCaret,
  toWire,
  wireSlice,
} from "./chips";
import type { TaskRef } from "./tasks";

const C: TaskRef = { id: "C", slug: "chat-search", title: "Search the chat history" };
const B: TaskRef = { id: "B", slug: "e2e-ticket", title: "Wire the e2e suite" };
const CATALOG: Catalog = {
  bare: new Set(),
  commands: new Map([["review", "Review the diff"]]),
  skills: new Map([
    ["answer-minecraft", "Minecraft questions"],
    ["audit", ""],
  ]),
};
const skill = (name: string): Chip => ({ command: `skill:${name}`, kind: "skill", name });
const task = (t: TaskRef): Chip => ({ kind: "task", task: t });

/** `text` with each chip's label in it, tracked. */
function labelled(...parts: (string | Chip)[]): { text: string; refs: RefRange[] } {
  let text = "";
  const refs: RefRange[] = [];
  for (const part of parts) {
    if (typeof part === "string") {
      text += part;
    } else {
      const label = chipLabel(part);
      refs.push({ chip: part, end: text.length + label.length, start: text.length });
      text += label;
    }
  }
  return { refs, text };
}

describe("scanTokens", () => {
  it("finds an inline skill where the agent reads one, with its place", () => {
    expect(scanTokens("Test /skill:answer-minecraft babiou", CATALOG)).toEqual([
      { chip: skill("answer-minecraft"), end: 28, start: 5 },
    ]);
    expect(scanTokens("/skill:audit", null)).toEqual([{ chip: skill("audit"), end: 12, start: 0 }]);
  });

  it("leaves a skill inside code, inside a word, or not yet ended as text", () => {
    expect(scanTokens("run `/skill:audit` now", CATALOG)).toEqual([]);
    expect(scanTokens("a/skill:audit", CATALOG)).toEqual([]);
    expect(scanTokens("/skill:audit]", CATALOG)).toEqual([]);
  });

  it("reads a command only at the start, and only one the page or the agent knows", () => {
    expect(scanTokens("/compact keep tests", null)).toEqual([
      { chip: { kind: "command", name: "compact" }, end: 8, start: 0 },
    ]);
    expect(scanTokens("/review", CATALOG)).toEqual([
      { chip: { kind: "command", name: "review" }, end: 7, start: 0 },
    ]);
    expect(scanTokens("/tmp is full", CATALOG)).toEqual([]);
    expect(scanTokens("then /compact", CATALOG)).toEqual([]);
    expect(scanTokens("/review", null)).toEqual([]);
  });

  it("reads a leading skill as one only where the agent lists it without `skill:`", () => {
    expect(scanTokens("/audit hi", CATALOG)).toEqual([]);
    expect(scanTokens("/audit hi", { ...CATALOG, bare: new Set(["audit"]) })).toEqual([
      { chip: { command: "audit", kind: "skill", name: "audit" }, end: 6, start: 0 },
    ]);
  });

  it("reads files only when asked, and only paths", () => {
    const text = "see @src/a.ts and @octo";
    expect(scanTokens(text, null)).toEqual([]);
    expect(scanTokens(text, null, { files: true })).toEqual([
      { chip: { kind: "file", path: "src/a.ts" }, end: 13, start: 4 },
    ]);
    const paths = (t: string) =>
      scanTokens(t, null, { files: true }).map((k) => (k.chip.kind === "file" ? k.chip.path : ""));
    expect(paths("@package.json @src/ @tanstack/react-router")).toEqual(["package.json", "src/"]);
    expect(paths("@src/app/ and @docker/")).toEqual(["src/app/", "docker/"]);
  });

  it("reads ticket references anywhere, a skill named in a title staying inside it", () => {
    const odd: TaskRef = { id: "Z", slug: "z", title: "Fix /skill:do now" };
    const wire = `why [task Z · z · Fix /skill:do now] /skill:audit x`;
    expect(scanTokens(wire, null).map((t) => t.chip)).toEqual([task(odd), skill("audit")]);
  });
});

describe("the wire", () => {
  it("round-trips a message's chips, in order", () => {
    const { refs, text } = labelled(
      "why is ",
      task(C),
      " blocked by ",
      task(B),
      " ",
      skill("audit"),
      " ok",
    );
    const wire = toWire(text, refs);
    expect(wire).toBe(
      "why is [task C · chat-search · Search the chat history] blocked by [task B · e2e-ticket · Wire the e2e suite] /skill:audit ok",
    );
    expect(fromWire(wire, null)).toEqual({ refs, text });
  });

  it("keeps a skill a word of its own when text or another chip is written against it", () => {
    const { refs, text } = labelled("run", skill("audit"), "now");
    expect(toWire(text, refs)).toBe("run /skill:audit now");
    const two = labelled(skill("audit"), task(C), skill("audit"));
    expect(toWire(two.text, two.refs)).toBe(
      "/skill:audit [task C · chat-search · Search the chat history] /skill:audit",
    );
  });

  it("copies a chip the selection only touches whole", () => {
    const { refs, text } = labelled("run ", skill("audit"), " now");
    expect(wireSlice(text, refs, 6, 15)).toBe("/skill:audit now");
    expect(wireSlice(text, refs, 0, 3)).toBe("run");
  });
});

describe("nextPromotion", () => {
  it("makes a chip of a `/` word once a space ends it, never while the caret is on it", () => {
    expect(nextPromotion("/skill:a ", 9, [], null)?.chip).toEqual(skill("a"));
    expect(nextPromotion("/skill:a", 8, [], null)).toBeNull();
    expect(nextPromotion("/skill:a x", 8, [], null)).toBeNull();
    expect(nextPromotion("/skill:a x", 10, [], null)?.chip).toEqual(skill("a"));
  });

  it("makes a chip of pasted ticket wire at once", () => {
    const wire = "[task C · chat-search · Search the chat history]";
    expect(nextPromotion(wire, wire.length, [], null)).toEqual({
      chip: task(C),
      end: wire.length,
      start: 0,
    });
  });

  it("never makes a file chip: `@` words become files only when chosen", () => {
    expect(nextPromotion("@src/a.ts ", 10, [], null)).toBeNull();
  });
});

describe("adoptLabels", () => {
  it("tracks again a remembered label put back as bare text (an undo, a redo, a drag)", () => {
    const { refs, text } = labelled("a ", skill("audit"), " b");
    const known = new Map([[chipLabel(skill("audit")), skill("audit")]]);
    expect(adoptLabels(text, [], known)).toEqual(refs);
    expect(adoptLabels(text, refs, known)).toBe(refs);
    expect(adoptLabels(`x${SPACER}other`, [], known)).toEqual([]);
  });
});

describe("parseChips", () => {
  it("splits a sent message into words and chips", () => {
    expect(parseChips("Test /skill:answer-minecraft babiou @a/b.md", CATALOG)).toEqual([
      { text: "Test " },
      { chip: skill("answer-minecraft") },
      { text: " babiou " },
      { chip: { kind: "file", path: "a/b.md" } },
    ]);
  });
});

describe("a chosen folder or extensionless file", () => {
  const folder: Chip = { kind: "file", path: "src/app/" };
  const makefile: Chip = { kind: "file", path: "Makefile" };

  it("is written to the agent as `@` and its path", () => {
    const { refs, text } = labelled("see ", folder, " and ", makefile);
    expect(toWire(text, refs)).toBe("see @src/app/ and @Makefile");
  });

  it("is a label of its path in the composer, and a name and hint of it", () => {
    expect(chipLabel(folder)).toBe(`${SPACER}src/app/`);
    expect(chipLabel(makefile)).toBe(`${SPACER}Makefile`);
    expect(chipHint(folder, CATALOG)).toBe("src/app/");
    expect(chipSpoken(folder, CATALOG)).toBe("folder src/app/");
    expect(chipSpoken(makefile, CATALOG)).toBe("file Makefile");
  });

  it("comes back as a chip when a folder's wire text is read back from a sent message", () => {
    expect(parseChips("open @src/app/ now", null)).toEqual([
      { text: "open " },
      { chip: folder },
      { text: " now" },
    ]);
  });
});

describe("a chip in the composer", () => {
  const { refs, text } = labelled("hi ", task(C), " there");
  const ref = refs[0] as RefRange;

  it("moves with text typed before it and stays put for text typed after", () => {
    expect(editRefs(text, `oh ${text}`, 3, [ref]).refs).toEqual([
      { ...ref, end: ref.end + 3, start: ref.start + 3 },
    ]);
    expect(editRefs(text, `${text}!`, text.length + 1, [ref]).refs).toEqual([ref]);
  });

  it("goes whole on a Backspace at its end", () => {
    const after = text.slice(0, ref.end - 1) + text.slice(ref.end);
    expect(editRefs(text, after, ref.end - 1, [ref])).toEqual({
      caret: 3,
      refs: [],
      text: "hi  there",
    });
  });

  it("goes whole when a selection covers half of it", () => {
    const after = `hi ${text.slice(ref.start + 6)}`;
    expect(editRefs(text, after, 3, [ref])).toEqual({ caret: 3, refs: [], text: "hi  there" });
  });

  it("stays when the character typed at its edge equals its last one", () => {
    // "…#C" then "C" typed right after it: the change is after the chip, not inside it.
    const after = `${text.slice(0, ref.end)}C${text.slice(ref.end)}`;
    expect(editRefs(text, after, ref.end + 1, [ref]).refs).toEqual([ref]);
  });

  it("keeps the caret off its inside, stepping the way it came", () => {
    expect(snapCaret(ref.start + 2, ref.start, [ref])).toBe(ref.end);
    expect(snapCaret(ref.end - 2, ref.end, [ref])).toBe(ref.start);
    expect(snapCaret(1, 0, [ref])).toBe(1);
  });
});

describe("chipHint", () => {
  it("says a ticket's slug and title", () => {
    expect(chipHint({ kind: "task", task: C }, CATALOG)).toBe(
      "chat-search · Search the chat history",
    );
  });

  it("says a skill the session does not have is missing", () => {
    expect(chipHint(skill("nope"), CATALOG)).toBe("No such skill: nope");
  });

  it("names a skill that has no description, and gives the one that has", () => {
    expect(chipHint(skill("audit"), CATALOG)).toBe("Skill audit");
    expect(chipHint(skill("answer-minecraft"), CATALOG)).toBe("Minecraft questions");
  });

  it("names a skill while the catalog is unread, not missing", () => {
    expect(chipHint(skill("audit"), null)).toBe("Skill audit");
  });

  it("gives an agent command's description, or a built-in's when the agent lists none", () => {
    expect(chipHint({ kind: "command", name: "review" }, CATALOG)).toBe("Review the diff");
    expect(chipHint({ kind: "command", name: "tree" }, CATALOG)).toBe(
      "Go back to an earlier message",
    );
    expect(chipHint({ kind: "command", name: "tree" }, null)).toBe("Go back to an earlier message");
    expect(chipHint({ kind: "command", name: "new" }, null)).toBe("Start a new conversation");
  });

  it("names a command it knows no description of", () => {
    expect(chipHint({ kind: "command", name: "mystery" }, CATALOG)).toBe("Command /mystery");
  });

  it("gives a file's path", () => {
    expect(chipHint({ kind: "file", path: "src/main.ts" }, CATALOG)).toBe("src/main.ts");
  });
});
