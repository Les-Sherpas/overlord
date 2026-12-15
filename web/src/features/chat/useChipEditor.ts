import {
  adoptLabels,
  type Catalog,
  type Chip,
  chipLabel,
  editRefs,
  historyRefs,
  nextPromotion,
  type RefRange,
  snapCaret,
  wireSlice,
} from "@overlord/core/chat/chips";
import { type EditorState, EMPTY_EDITOR, editorReducer } from "@overlord/core/chat/editor";
import {
  type ChangeEvent,
  type ClipboardEvent,
  type RefObject,
  type SyntheticEvent,
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
} from "react";

/** How the box's text changed: typed or pasted, an undo or a redo, or anything else (a deletion, a cut, a drop). */
type How = "insert" | "history" | "other";

/** Typed or pasted, never an undo, a deletion or an IME composition still under way. */
export function howChanged({
  event: native,
  value,
  before,
}: {
  readonly event: Event;
  readonly value: string;
  readonly before: string;
}): How {
  const kind = native instanceof InputEvent ? native.inputType : "";
  const composing = native instanceof InputEvent && native.isComposing;
  if (!composing && kind !== "insertCompositionText") {
    if (kind.startsWith("insert") || (kind === "" && value.length > before.length)) {
      return "insert";
    }
  }
  return kind.startsWith("history") ? "history" : "other";
}

/** `refs` with the chip an edit was writing (`chip`) among them, once the edit drew its label whole where no chip is. */
function withWritten(
  text: string,
  refs: readonly RefRange[],
  chip: RefRange | null,
): readonly RefRange[] {
  if (
    chip === null ||
    text.slice(chip.start, chip.end) !== chipLabel(chip.chip) ||
    refs.some((r) => r.start < chip.end && r.end > chip.start)
  ) {
    return refs;
  }
  return [...refs, chip].sort((a, b) => a.start - b.start);
}

/**
 * Puts `insert` in place of `[start, end)` in `field` through the browser's own editing, so Ctrl+Z takes back each
 * change alone; false where it has none, or refused the edit.
 */
function browserEdit(
  field: HTMLTextAreaElement | null,
  start: number,
  end: number,
  insert: string,
): boolean {
  if (field === null || typeof document.execCommand !== "function") {
    return false;
  }
  field.focus();
  field.setSelectionRange(start, end);
  return document.execCommand(insert === "" ? "delete" : "insertText", false, insert);
}

/**
 * The chip a word typed in full becomes once drawn, and `after`, where the caret then goes to stay where it was among
 * the words around it; null when no word becomes one.
 */
function promotionOf(
  text: string,
  caret: number,
  refs: readonly RefRange[],
  catalog: Catalog | null,
): (RefRange & { readonly after: number }) | null {
  const token = nextPromotion(text, caret, refs, catalog);
  if (token === null) {
    return null;
  }
  const shift = chipLabel(token.chip).length - (token.end - token.start);
  return { ...token, after: caret >= token.end ? caret + shift : caret };
}

/**
 * Copies the box's selection as the text the agent would read, every chip it touches whole: pasted anywhere, it is the
 * words sent. True when it took the copy; a selection in a box with no chip, or none, the browser copies itself.
 */
function copyWire(
  event: ClipboardEvent<HTMLTextAreaElement>,
  text: string,
  refs: readonly RefRange[],
): boolean {
  const { selectionStart: from, selectionEnd: to } = event.currentTarget;
  if (refs.length === 0 || from === to) {
    return false;
  }
  event.preventDefault();
  event.clipboardData.setData("text/plain", wireSlice(text, refs, from, to));
  return true;
}

/** What a cut of `[from, to)` takes from the box: the selection grown to every chip it touches whole. */
function cutRange(
  refs: readonly RefRange[],
  from: number,
  to: number,
): { readonly start: number; readonly end: number } {
  const touched = refs.filter((r) => r.start < to && r.end > from);
  return {
    end: Math.max(to, ...touched.map((r) => r.end)),
    start: Math.min(from, ...touched.map((r) => r.start)),
  };
}

/**
 * Where the selection of `field` starts once it settles: a caret never rests inside a chip, it steps over it the way
 * it came (from `caret`), and the box's own caret is moved there.
 */
function settledCaret(
  field: HTMLTextAreaElement,
  caret: number,
  refs: readonly RefRange[],
): number {
  if (field.selectionStart !== field.selectionEnd) {
    return field.selectionStart;
  }
  const next = snapCaret(field.selectionStart, caret, refs);
  if (next !== field.selectionStart) {
    field.setSelectionRange(next, next);
  }
  return next;
}

/**
 * What follows each drawing of the box: the caret a kept draft (`initial`) was left with, put back on mount without
 * taking the focus; the caret an edit asked for (`caretAfter`), put back once its text is drawn; the chip layer
 * (`mirror`) scrolled with the box; and the text as last drawn (`drawnText`).
 */
function useDrawnBox(
  box: RefObject<HTMLTextAreaElement | null>,
  initial: Pick<EditorState, "caret"> | null,
  text: string,
) {
  /** The layer behind the box that draws each chip, scrolled with it. */
  const mirror = useRef<HTMLDivElement>(null);
  /** Where the caret goes once the text a completion or the tree wrote is drawn. */
  const caretAfter = useRef<number | null>(null);
  /** The box's text as last drawn: a prompt that lands clears the box only if nothing was typed since it went. */
  const drawnText = useRef(text);

  // biome-ignore lint/correctness/useExhaustiveDependencies: once, on mount: the caret the draft was left with.
  useLayoutEffect(() => {
    if (initial !== null) {
      box.current?.setSelectionRange(initial.caret, initial.caret);
    }
  }, []);

  useLayoutEffect(() => {
    const field = box.current;
    if (field !== null) {
      if (caretAfter.current !== null) {
        field.focus();
        field.setSelectionRange(caretAfter.current, caretAfter.current);
        caretAfter.current = null;
      }
      if (mirror.current !== null) {
        mirror.current.scrollTop = field.scrollTop;
      }
    }
    drawnText.current = text;
  });

  return { caretAfter, drawnText, mirror };
}

/**
 * A word typed in full becomes its chip once drawn, the caret staying where it was among the words around it. Only after
 * an insert (`promote`, which it clears), and once the edit that ended it is over: the browser refuses an edit of its
 * own from inside another one's events.
 */
function useChipPromotion({
  box,
  promote,
  editor,
  catalog,
  replace,
}: {
  readonly box: RefObject<HTMLTextAreaElement | null>;
  readonly promote: RefObject<boolean>;
  readonly editor: Pick<EditorState, "caret" | "refs" | "text">;
  readonly catalog: Catalog | null;
  readonly replace: (
    start: number,
    end: number,
    insert: string,
    to: { readonly chip: Chip; readonly after: number },
  ) => void;
}) {
  const { caret, refs, text } = editor;
  useEffect(() => {
    if (!promote.current) {
      return;
    }
    promote.current = false;
    const token = promotionOf(text, caret, refs, catalog);
    if (token === null) {
      return;
    }
    queueMicrotask(() => {
      // Typed on since: the next edit promotes from its own text.
      if (box.current?.value === text) {
        replace(token.start, token.end, chipLabel(token.chip), {
          after: token.after,
          chip: token.chip,
        });
      }
    });
  });
}

/**
 * The composer's text and its chips: the editor state, the layer behind the box that draws each chip (`mirror`), and the
 * ways text goes in. `box` is the textarea; `catalog` names the skills and commands a typed word may become a chip of;
 * `initial` is a kept draft's text, caret and chips, null for an empty box.
 */
export function useChipEditor(
  box: RefObject<HTMLTextAreaElement | null>,
  catalog: Catalog | null,
  initial: Pick<EditorState, "caret" | "refs" | "text"> | null,
) {
  const [editor, dispatch] = useReducer(editorReducer, initial, (draft) =>
    draft === null ? EMPTY_EDITOR : { ...EMPTY_EDITOR, ...draft },
  );
  const { caret, refs, text } = editor;
  const { caretAfter, drawnText, mirror } = useDrawnBox(box, initial, text);
  /** Every chip made here, by label: an undo, a redo or a drag puts a label back as bare text (`adoptLabels`). */
  const known = useRef(
    new Map<string, Chip>((initial?.refs ?? []).map((r) => [chipLabel(r.chip), r.chip])),
  );
  /** The chip the edit under way writes: the next change of the box tracks it. */
  const writing = useRef<RefRange | null>(null);
  /** Something was just typed or pasted: once drawn, a word typed in full may become a chip (`nextPromotion`). */
  const promote = useRef(false);

  const remember = (chips: readonly RefRange[]) => {
    for (const r of chips) {
      known.current.set(chipLabel(r.chip), r.chip);
    }
  };

  /** Puts `next` in the box, the caret at `nextCaret`, with the chips it holds (none, unless said). */
  const write = (next: string, nextCaret: number, nextRefs: readonly RefRange[] = []) => {
    remember(nextRefs);
    dispatch({ caret: nextCaret, refs: nextRefs, text: next, type: "edit" });
    caretAfter.current = nextCaret;
  };

  /**
   * The box's text after a change to `value`, the caret at `at`: the chips the change cut into go whole, the chip
   * being written (`writing`) and any remembered label put back (`adoptLabels`) are tracked. `how`: `insert` when
   * text was typed or pasted, so a word it ended may become a chip once drawn; `history` for an undo or a redo, which
   * puts the browser's own text back, never cutting a chip's rest.
   */
  const changed = (value: string, at: number, how: How) => {
    const edited = (how === "history" ? historyRefs : editRefs)(text, value, at, refs);
    const chip = writing.current;
    writing.current = null;
    const next = adoptLabels(
      edited.text,
      withWritten(edited.text, edited.refs, chip),
      known.current,
    );
    dispatch({ caret: edited.caret, refs: next, text: edited.text, type: "edit" });
    promote.current = how === "insert";
    return edited;
  };

  /**
   * Puts `insert` in place of `[start, end)`, the caret then at `to.after` (the insert's end by default), and tracks
   * `to.chip` there. Through the browser's own editing where it has it, so Ctrl+Z takes back each change alone; else
   * the state is written directly.
   */
  const replace = (
    start: number,
    end: number,
    insert: string,
    to: { readonly chip?: Chip; readonly after?: number } = {},
  ) => {
    const { after, chip } = to;
    const at = after ?? start + insert.length;
    if (chip !== undefined) {
      known.current.set(chipLabel(chip), chip);
      writing.current = { chip, end: start + chipLabel(chip).length, start };
    }
    if (!browserEdit(box.current, start, end, insert)) {
      changed(
        text.slice(0, start) + insert + text.slice(end),
        at,
        chip === undefined ? "other" : "insert",
      );
    }
    caretAfter.current = at;
  };

  /** Puts a message from elsewhere (a rewound one) in place of the whole box, as one edit Ctrl+Z takes back. */
  const load = (next: string, nextRefs: readonly RefRange[]) => {
    remember(nextRefs);
    replace(0, text.length, next);
  };

  useChipPromotion({ box, catalog, editor, promote, replace });

  const onChange = (event: ChangeEvent<HTMLTextAreaElement>) => {
    const value = event.target.value;
    const how = howChanged({ before: text, event: event.nativeEvent, value });
    const edited = changed(value, event.target.selectionStart, how);
    if (edited.text !== value) {
      // An edit cut into a chip: the rest of it went too, so the caret is put back by hand.
      caretAfter.current = edited.caret;
    }
  };

  const onCopy = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    copyWire(event, text, refs);
  };

  const onCut = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const from = event.currentTarget.selectionStart;
    const to = event.currentTarget.selectionEnd;
    if (copyWire(event, text, refs)) {
      const cut = cutRange(refs, from, to);
      replace(cut.start, cut.end, "");
    }
  };

  const onSelect = (event: SyntheticEvent<HTMLTextAreaElement>) => {
    dispatch({ caret: settledCaret(event.currentTarget, caret, refs), type: "select" });
  };

  const onScroll = (event: SyntheticEvent<HTMLTextAreaElement>) => {
    if (mirror.current !== null) {
      mirror.current.scrollTop = event.currentTarget.scrollTop;
    }
  };

  return {
    dispatch,
    drawnText,
    editor,
    load,
    mirror,
    onChange,
    onCopy,
    onCut,
    onScroll,
    onSelect,
    replace,
    write,
  };
}
