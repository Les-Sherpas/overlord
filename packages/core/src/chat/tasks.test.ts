import type { TableTicket } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { taskToken } from "./slash";
import { formatTaskRef, matchSubjects, parseTaskRefs } from "./tasks";

/** A ticket as the snapshot lists it: `[id, slug, title, closed, created seconds]`. */
function subject([id, slug, title, closed, created]: readonly [
  string | null,
  string,
  string,
  boolean,
  number,
]): TableTicket {
  const at = new Date(created * 1000).toISOString();
  return {
    session: null,
    closed: closed ? at : null,
    created: at,
    id,
    level: "NONE",
    slug,
    title,
  };
}

describe("taskToken", () => {
  it("reads a `$` starting a word, at the start or after a space", () => {
    expect(taskToken("$C", 2)).toEqual({ query: "C", start: 0 });
    expect(taskToken("why is $ch", 10)).toEqual({ query: "ch", start: 7 });
    expect(taskToken("why is $", 8)).toEqual({ query: "", start: 7 });
  });

  it("never fires inside a word or inside code", () => {
    expect(taskToken("a$b", 3)).toBeNull();
    expect(taskToken("run `echo $HO", 13)).toBeNull();
    expect(taskToken("```\necho $HO", 12)).toBeNull();
    expect(taskToken("`x` and $C", 10)).toEqual({ query: "C", start: 8 });
  });
});

describe("matchTasks", () => {
  const subjects = [
    subject(["CD", "chat-done", "Chat done", true, 30]),
    subject(["A", "usage-bar", "Show the usage", false, 10]),
    subject(["C", "chat-search", "Search the chat history", false, 20]),
    subject([null, "chat-old", "Chat from before ids", false, 40]),
  ];

  it("puts the exact id first, then ids ignoring case, then id prefixes", () => {
    expect(matchSubjects(subjects, "C").map((s) => s.id)).toEqual(["C", "CD"]);
    expect(matchSubjects(subjects, "c").map((s) => s.id)).toEqual(["C", "CD"]);
    expect(matchSubjects(subjects, "cd").map((s) => s.id)).toEqual(["CD"]);
  });

  it("finds by slug and title words, open tickets before closed ones, newest first", () => {
    expect(matchSubjects(subjects, "chat hist").map((s) => s.id)).toEqual(["C"]);
    expect(matchSubjects(subjects, "usage").map((s) => s.id)).toEqual(["A"]);
    expect(matchSubjects(subjects, "").map((s) => s.id)).toEqual(["C", "A", "CD"]);
  });

  it("leaves out a ticket without an id: no reference can name it", () => {
    expect(matchSubjects(subjects, "chat").map((s) => s.slug)).toEqual([
      "chat-search",
      "chat-done",
    ]);
  });
});

describe("the wire format", () => {
  it("keeps a title with a bracket or a line break readable as one reference", () => {
    const odd = { id: "Z", slug: "odd", title: "Fix [x]\nnow" };
    expect(formatTaskRef(odd)).toBe("[task Z · odd · Fix [x) now]");
    expect(parseTaskRefs(`see ${formatTaskRef(odd)}`).at(-1)).toEqual({
      task: { id: "Z", slug: "odd", title: "Fix [x) now" },
    });
  });

  it("reads back every ticket id overlord writes, `-` and `_` included", () => {
    for (const id of ["B-", "_A", "A_-9"]) {
      const task = { id, slug: "s", title: "t" };
      const wire = formatTaskRef(task);
      expect(parseTaskRefs(wire)).toEqual([{ task }]);
    }
  });

  it("leaves a near miss as text", () => {
    expect(parseTaskRefs("[task x] and [task C · Bad Slug · t]")).toEqual([
      { text: "[task x] and [task C · Bad Slug · t]" },
    ]);
  });
});
