import type { AskJson, EndedPin, PinView, Snapshot, Todo } from "@overlord/api/client/types.gen";
import { shown } from "@overlord/api/snapshot";
import { todosOn as todosShown } from "@overlord/api/todos";
import type { Vocab } from "@overlord/api/vocab";
import { artifactOfPin } from "@overlord/core/artifacts/pins";
import { word } from "@overlord/core/vocab";
import { notesText } from "./notes.i18n";

/** The levels, most urgent first: the order a pin sorts in. */
const LEVELS: readonly Todo["level"][] = ["CRITICAL", "HIGH", "MEDIUM", "LOW", "NONE"];

/** Where in `LEVELS` a level sorts: a level the list does not know sorts last. */
function levelRank(level: string): number {
  const at = LEVELS.findIndex((l) => l === level);
  return at === -1 ? LEVELS.length : at;
}

/** Two ISO instants in order, the newest first or the oldest first; an unknown instant last either way. */
function byInstant(a: string | null, b: string | null, newest: boolean): number {
  if (a === null || b === null) {
    return Number(a === null) - Number(b === null);
  }
  return newest ? Date.parse(b) - Date.parse(a) : Date.parse(a) - Date.parse(b);
}

/**
 * Every open pin, notes and documents alike, the main session's and those a workspace job or a published artifact
 * holds: the most urgent level first, then the newest. A pin that waits on a todo is left out while the todos are
 * off, as the todo it waits on cannot be shown.
 */
export function mainPins(pins: readonly PinView[], todosOn: boolean): PinView[] {
  return pins
    .filter((p) => todosOn || p.until?.kind !== "todo")
    .toSorted(
      (a, b) => levelRank(a.level) - levelRank(b.level) || byInstant(a.created, b.created, true),
    );
}

/**
 * What the Notes page lists: whether the workspace shows its pins (`on`, Settings → Panel), the open ones in `mainPins`
 * order (null while the status that holds them is not read) and the ones that ended lately.
 */
export type Notes = {
  readonly on: boolean;
  readonly open: readonly PinView[] | null;
  readonly done: readonly EndedPin[];
};

export function readNotes(snapshot: Snapshot): Notes {
  const status = snapshot.status;
  return {
    done: status?.pins_done ?? [],
    on: shown(snapshot, "pins"),
    open: status?.pins === undefined ? null : mainPins(status.pins, todosShown(snapshot)),
  };
}

/** The rail's count for Notes: the open notes and documents; null while pins are off or not read. */
export function openNotesCount(snapshot: Snapshot): number | null {
  const notes = readNotes(snapshot);
  return notes.on ? (notes.open?.length ?? null) : null;
}

/** The main session's open asks, oldest first (an ask of unknown age last): the order they have waited in. */
export function mainAsks(asks: readonly AskJson[], main: string): AskJson[] {
  return asks
    .filter((a) => a.session === main)
    .toSorted((a, b) => byInstant(a.created, b.created, false) || a.id - b.id);
}

/** What ends a pin, as its chip says it: `#687 lands`, `ticket fix-login closes`, `todo T12 closes`. */
export function untilLabel(until: NonNullable<PinView["until"]>, vocab: Vocab): string {
  switch (until.kind) {
    case "pr":
      return notesText("prLands", { number: until.ref.split("#").at(-1) ?? until.ref });
    case "ticket":
      return notesText("closes", { ref: until.ref, term: word(vocab, "ticket") });
    case "todo":
      return notesText("closes", { ref: until.ref, term: word(vocab, "todo") });
  }
}

/** Why a pin left the open notes, as its Done row says it: `Ticket fix-login closed`, `#687 merged or closed`, `Marked done`. */
export function endedLabel(pin: EndedPin, vocab: Vocab): string {
  const ref = pin.until?.ref ?? "";
  switch (pin.ended) {
    case "expired":
      return notesText("expired");
    case "ticket":
    case "todo": {
      const name = word(vocab, pin.ended);
      return notesText("closed", { ref, term: `${name.charAt(0).toUpperCase()}${name.slice(1)}` });
    }
    case "pr":
      return notesText("prClosed", { number: ref.split("#").at(-1) ?? ref });
    case "file":
      return notesText("fileGone");
    case "artifact":
      return notesText("answered");
    case "replaced":
      return notesText("replaced");
    case "done":
      return notesText("done");
  }
}

/**
 * Whether Undo can bring an ended pin back: one marked done or answered, before its expiry. One whose ticket, pull
 * request or file ended it would leave again at once.
 */
export function undoable(pin: EndedPin, now: number): boolean {
  const reopens = pin.ended === "done" || pin.ended === "artifact";
  return reopens && (pin.expires === null || Date.parse(pin.expires) > now);
}

/** The question cut short for a button's name, so each one says which question it acts on. */
export function excerpt(text: string): string {
  if (text.length <= 48) {
    return text;
  }
  const cut = text.slice(0, 47);
  const space = cut.lastIndexOf(" ");
  return `${(space > 24 ? cut.slice(0, space) : cut).trimEnd()}…`;
}

/** Past a day, a question's age turns warn: it has waited long. */
const STALE_MS = 86_400_000;

/** Whether `ask` has waited past a day, against `now`. */
export function askIsStale(ask: Pick<AskJson, "created">, now: number): boolean {
  return ask.created !== null && now - Date.parse(ask.created) >= STALE_MS;
}

/** A pin's place in the kind filter: an artifact's pin counts with the documents. */
export function kindOf(pin: PinView): PinView["kind"] {
  return artifactOfPin(pin) === null ? pin.kind : "doc";
}
