import { describe, expect, it } from "vitest";
import { type EditorState, EMPTY_EDITOR, editorReducer } from "./editor";

const edit = (state: EditorState, text: string) =>
  editorReducer(state, { caret: text.length, refs: [], text, type: "edit" });

describe("completion dismissal", () => {
  it("keeps the query dismissed until the text changes, but does not dismiss a retyped query", () => {
    const typed = edit(EMPTY_EDITOR, "/rev");
    const closed = editorReducer(typed, { type: "dismiss" });
    const moved = editorReducer(closed, { caret: 2, type: "select" });
    expect(edit(moved, "/rev").dismissed).toBe("/rev");
    const retyped = edit(edit(closed, "/revi"), "/rev");
    expect(retyped.dismissed).not.toBe(retyped.text);
  });
});
