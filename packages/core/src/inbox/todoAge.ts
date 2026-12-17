import type { Todo } from "@overlord/api/client/types.gen";
import { locale } from "../i18n/language";
import { sourceLabel } from "../sources";
import { DAY_MS, msOf } from "../time";
import { todoAgeText } from "./todoAge.i18n";

/** Whom a commitment came from, as its badge's tooltip says it. */
export function committedTitle(commitment: NonNullable<Todo["commitment"]>): string {
  return todoAgeText(commitment === "made" ? "commitMade" : "commitAsked");
}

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
    return {
      overdue: true,
      text: days === 0 ? todoAgeText("overdue") : todoAgeText("overdueDays", { n: -days }),
    };
  }
  if (days === 0) {
    return { overdue: false, text: todoAgeText("dueToday") };
  }
  return {
    overdue: false,
    text: days === 1 ? todoAgeText("dueTomorrow") : todoAgeText("dueIn", { n: days }),
  };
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
  return new Date(msOf(seconds)).toLocaleString(locale(), {
    dateStyle: "medium",
    timeStyle: "short",
  });
}

/** The request's verb: `you said` for a commitment the user made themself, `asked` for anything someone wrote to them. */
export function askedWord(todo: Todo): string {
  return todoAgeText(todo.commitment === "made" ? "youSaid" : "asked");
}

/**
 * The age's tooltip: the request's exact date and time and its channel, and when it was last asked again if a later
 * message about it came; for a todo resting on no dated message, when it was added.
 */
export function ageTitle(todo: Todo): string {
  if (todo.cited_ts === null) {
    return todoAgeText("added", { at: dateTime(todo.created_ts) });
  }
  const verb = askedWord(todo);
  const asked = todoAgeText("askedOn", {
    at: dateTime(todo.cited_ts),
    channel: sourceLabel(todo.channel),
    verb: `${verb.charAt(0).toUpperCase()}${verb.slice(1)}`,
  });
  const last = Math.max(todo.cited_ts, ...todo.sources.map((s) => s.msg_ts ?? 0));
  return last - todo.cited_ts < 60
    ? asked
    : todoAgeText("lastAsked", { asked, at: dateTime(last) });
}
