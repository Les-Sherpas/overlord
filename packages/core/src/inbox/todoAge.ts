import type { Todo } from "@overlord/api/client/types.gen";
import { sourceLabel } from "../sources";
import { LOCALE, msOf } from "../time";

/** Whom a commitment came from, as its badge's tooltip says it. */
export const COMMITTED_TITLES: Readonly<Record<NonNullable<Todo["commitment"]>, string>> = {
  asked: "You accepted what the sender asked you to take on",
  made: "You said you would do this",
};

/** A day, in the page's milliseconds. */
const DAY_MS = 86_400_000;

/** The local calendar day of `ms`, as a count of days: two instants on one day share it. */
function dayOf(ms: number): number {
  const at = new Date(ms);
  return Math.round(new Date(at.getFullYear(), at.getMonth(), at.getDate()).getTime() / DAY_MS);
}

/** When an open commitment is due, against `now`: `{text, overdue}`; null when it has no deadline or is closed. */
export function dueOf(
  todo: Todo,
  now: number,
): { readonly text: string; readonly overdue: boolean } | null {
  if (todo.commitment === null || todo.due_ts === null || todo.band === "closed") {
    return null;
  }
  const due = msOf(todo.due_ts);
  const days = dayOf(due) - dayOf(now);
  if (due < now) {
    return { overdue: true, text: days === 0 ? "overdue" : `overdue ${-days}d` };
  }
  if (days === 0) {
    return { overdue: false, text: "due today" };
  }
  return { overdue: false, text: days === 1 ? "due tomorrow" : `due in ${days}d` };
}

/**
 * When a todo's age counts from: when it was requested, the first message it rests on, whose time its citation says;
 * else, for a todo resting on no dated message (one added from the panel), when it was added.
 */
export function agedFrom(todo: Todo): number {
  return todo.cited_ts ?? todo.created_ts;
}

/** An instant as the reader's locale writes a date and a time. */
export function dateTime(seconds: number): string {
  return new Date(msOf(seconds)).toLocaleString(LOCALE, {
    dateStyle: "medium",
    timeStyle: "short",
  });
}

/** The request's verb: `you said` for a commitment the user made themself, `asked` for anything someone wrote to them. */
export function askedWord(todo: Todo): string {
  return todo.commitment === "made" ? "you said" : "asked";
}

/**
 * The age's tooltip: the request's exact date and time and its channel, and when it was last asked again if a later
 * message about it came; for a todo resting on no dated message, when it was added.
 */
export function ageTitle(todo: Todo): string {
  if (todo.cited_ts === null) {
    return `Added ${dateTime(todo.created_ts)}`;
  }
  const verb = askedWord(todo);
  const asked = `${verb.charAt(0).toUpperCase()}${verb.slice(1)} ${dateTime(todo.cited_ts)} on ${sourceLabel(todo.channel)}`;
  const last = Math.max(todo.cited_ts, ...todo.sources.map((s) => s.msg_ts ?? 0));
  return last - todo.cited_ts < 60 ? asked : `${asked}, last asked ${dateTime(last)}`;
}
