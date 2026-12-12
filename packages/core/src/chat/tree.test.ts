import { describe, expect, it, vi } from "vitest";
import { treeRows } from "./tree";

function message(id: string, parentId: string | null, role: string, text: string) {
  return { id, message: { content: text, role }, parentId };
}

/** A message node; its role from its id: `u…` a user's, `a…` the assistant's. */
function turn(id: string, parentId: string | null, at: number, text: string) {
  const role = id.startsWith("u") ? "user" : "assistant";
  return { id, message: { content: text, role, timestamp: at }, parentId };
}

describe("treeRows", () => {
  it("keeps a chain at one depth, indents each branch of a fork, and skips nodes that draw no line", () => {
    const nodes = [
      message("u1", null, "user", "first question"),
      // A reply with nothing to draw: its child takes its place.
      { id: "m1", message: { content: [], role: "assistant" }, parentId: "u1" },
      message("a1", "m1", "assistant", "an answer\nmore"),
      message("u2", "a1", "user", "left way"),
      message("u3", "a1", "user", "right way"),
      message("a3", "u3", "assistant", "done"),
    ];
    expect(
      treeRows(nodes, "a3").map(({ id, depth, text, active, leaf }) => ({
        active,
        depth,
        id,
        leaf,
        text,
      })),
    ).toEqual([
      { active: true, depth: 1, id: "a3", leaf: true, text: "done" },
      { active: true, depth: 1, id: "u3", leaf: false, text: "right way" },
      { active: false, depth: 1, id: "u2", leaf: false, text: "left way" },
      { active: true, depth: 0, id: "a1", leaf: false, text: "an answer" },
      { active: true, depth: 0, id: "u1", leaf: false, text: "first question" },
    ]);
  });

  it("lists the newest message first, each branch under the newest message it holds", () => {
    const nodes = [
      turn("u1", null, 1, "first question"),
      turn("a1", "u1", 2, "an answer"),
      // The left branch, rewound away from, then gone back to and carried on after the right one.
      turn("u2", "a1", 3, "left way"),
      turn("a2", "u2", 4, "left answer"),
      turn("u4", "a2", 7, "left again"),
      turn("a4", "u4", 8, "left done"),
      turn("u3", "a1", 5, "right way"),
      turn("a3", "u3", 6, "right done"),
    ];
    expect(treeRows(nodes, "a4").map(({ id, depth }) => `${id}@${depth}`)).toEqual([
      "a4@1",
      "u4@1",
      "a2@1",
      "u2@1",
      "a3@1",
      "u3@1",
      "a1@0",
      "u1@0",
    ]);
  });

  it("logs a node that does not fit the agent's shape, and its child takes its place as a root", () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const nodes = [
      { id: 7, message: { content: "lost", role: "user" }, parentId: null },
      message("a1", "7", "assistant", "still here"),
    ];
    expect(treeRows(nodes, null).map(({ id, depth }) => ({ depth, id }))).toEqual([
      { depth: 0, id: "a1" },
    ]);
    expect(logged).toHaveBeenCalledWith(
      expect.stringMatching(/^1 of 2 session tree nodes do not fit/u),
    );
  });

  it("draws an assistant message that only called tools as its tool lines", () => {
    const nodes = [
      message("u1", null, "user", "list them"),
      {
        id: "a1",
        message: {
          content: [
            { arguments: { command: "ls" }, id: "c1", name: "bash", type: "toolCall" },
            { arguments: { command: "pwd" }, id: "c2", name: "bash", type: "toolCall" },
          ],
          role: "assistant",
        },
        parentId: "u1",
      },
    ];
    expect(treeRows(nodes, "a1").map(({ id, text }) => ({ id, text }))).toEqual([
      { id: "a1", text: "bash: ls, bash: pwd" },
      { id: "u1", text: "list them" },
    ]);
  });

  it("draws each of two roots one level in", () => {
    const nodes = [
      turn("u1", null, 1, "first start"),
      turn("a1", "u1", 2, "first answer"),
      turn("u2", null, 3, "second start"),
      turn("a2", "u2", 4, "second answer"),
    ];
    expect(treeRows(nodes, "a2").map(({ id, depth }) => `${id}@${depth}`)).toEqual([
      "a2@1",
      "u2@1",
      "a1@1",
      "u1@1",
    ]);
  });

  it("draws no line for a message of another role", () => {
    const nodes = [
      message("u1", null, "user", "asked"),
      message("t1", "u1", "toolResult", "a result"),
      message("a1", "t1", "assistant", "answered"),
    ];
    expect(treeRows(nodes, "a1").map(({ id }) => id)).toEqual(["a1", "u1"]);
  });
});
