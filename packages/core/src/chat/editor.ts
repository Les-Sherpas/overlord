/**
 * The composer's text as one state: what is written, where the caret is, the chips in it, which suggestion
 * is highlighted, and the text at which Esc closed the suggestions. They change together — any edit puts the highlight
 * back on the first suggestion — so one reducer owns that rule instead of every setter remembering it.
 */
import type { RefRange } from "./chips";

export type EditorState = {
  readonly text: string;
  readonly caret: number;
  /** The chips in `text`, each the range its label covers (`chips.ts`). */
  readonly refs: readonly RefRange[];
  readonly highlight: number;
  /** The text at which Esc closed the completions: they stay closed until it changes. */
  readonly dismissed: string | null;
};

type EditorAction =
  /** Typed, or written by a completion, a command or the tree, with the references the new text holds. */
  | {
      readonly type: "edit";
      readonly text: string;
      readonly caret: number;
      readonly refs: readonly RefRange[];
    }
  | { readonly type: "select"; readonly caret: number }
  | { readonly type: "highlight"; readonly index: number }
  | { readonly type: "dismiss" };

export const EMPTY_EDITOR: EditorState = {
  caret: 0,
  dismissed: null,
  highlight: 0,
  refs: [],
  text: "",
};

export function editorReducer(state: EditorState, action: EditorAction): EditorState {
  switch (action.type) {
    case "edit":
      return {
        caret: action.caret,
        dismissed: action.text === state.text ? state.dismissed : null,
        highlight: 0,
        refs: action.refs,
        text: action.text,
      };
    case "select":
      return { ...state, caret: action.caret };
    case "highlight":
      return { ...state, highlight: action.index };
    case "dismiss":
      return { ...state, dismissed: state.text };
  }
}
