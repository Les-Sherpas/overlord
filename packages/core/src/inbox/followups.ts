import type { EventFields, Followup, TodoListed } from "@overlord/api/client/types.gen";
import { writeFollowupAccept, writeFollowupDismiss } from "@overlord/api/inbox/followupWrites";
import { locale } from "../i18n/language";
import type { Act } from "../panel/actions";
import { sourceLabel } from "../sources";
import { clockTime, msOf } from "../time";
import { followupsText } from "./followups.i18n";

/** Yes or No: the answer the user picked; `done`, telling a commitment's person it is done. */
export type Answer = "yes" | "no" | "done";

/** Which follow-up the dialog carries out, and for an answer which one. */
export type Opening = { readonly id: number; readonly answer?: Answer | undefined };

/** An order with no report this long after it went out can be sent again (overlordd's `STALL_SECONDS`). */
const STALL_MS = 600_000;

/** How often the panel rereads the clock to show a stalled order. */
export const STALL_STEP_MS = 30_000;

/** The follow-ups the panel shows: all but those set aside, and the done replies, which their commitment carries. */
export function shownFollowups(todo: TodoListed): readonly Followup[] {
  return todo.followups.filter((f) => f.state !== "dismissed" && f.kind !== "done");
}

/** A commitment the user made themself, in their own message: nothing for them to answer. */
export function madeByUser(f: Followup): boolean {
  return f.kind === "commitment" && f.commitment?.origin === "made";
}

/** The newest reply telling a commitment's person it is done; none until the user started one. */
export function doneReply(todo: TodoListed): Followup | undefined {
  return todo.followups.filter((f) => f.kind === "done" && f.state !== "dismissed").at(-1);
}

/**
 * Whether the panel offers to tell the commitment's person it is done: the todo the user committed to is done, and no
 * reply saying so went out yet.
 */
export function offersDone(todo: TodoListed, f: Followup): boolean {
  return (
    f.kind === "commitment" &&
    todo.state === "done" &&
    todo.commitment !== null &&
    doneReply(todo)?.state !== "done"
  );
}

/** The follow-ups the user can still act on: those the row's menu offers. */
export function actionable(todo: TodoListed, now: number): readonly Followup[] {
  return shownFollowups(todo).filter(
    (f) => f.state === "open" || f.state === "ready" || f.state === "failed" || stalled(f, now),
  );
}

/** Whether an order went out `STALL_MS` ago with no report. */
export function stalled(f: Followup, now: number): boolean {
  return (
    (f.state === "looking" || f.state === "sending") &&
    f.kind === "calendar" &&
    f.dispatched_ts !== null &&
    now - msOf(f.dispatched_ts) >= STALL_MS
  );
}

/** A calendar change's action, as its button says it: "Create event". */
export function calendarVerb(op: NonNullable<Followup["calendar"]>["op"]): string {
  return followupsText(
    op === "create" ? "createEvent" : op === "delete" ? "deleteEvent" : "updateEvent",
  );
}

/** A change that names no field: a delete's. */
export const NO_EVENT: EventFields = {
  attendees: [],
  description: null,
  end: null,
  location: null,
  start: null,
  timezone: null,
  title: null,
};

/** The calendar a change goes to, as the user says it. */
export function calendarName(f: Followup): string {
  return followupsText(f.calendar?.calendar === "perso" ? "personalCalendar" : "workCalendar");
}

/** Who the answer goes to and where: "Bob Chen on Slack"; for a commitment the user made, whom they made it to. */
export function destination(f: Followup, recipient?: string): string {
  const to = f.commitment?.origin === "made" ? f.commitment.to : null;
  return followupsText("on", {
    channel: sourceLabel(f.target.channel),
    who: recipient ?? to ?? f.target.sender ?? followupsText("theSender"),
  });
}

/** A message's day as the reader's locale writes it: "28 Nov". */
export function dayOf(seconds: number): string {
  return new Date(msOf(seconds)).toLocaleDateString(locale(), { day: "numeric", month: "short" });
}

/**
 * A commitment's resolved deadline as the reader's locale writes it: "26 Nov" for a date (due by its end), "26 Nov,
 * 18:00" for a time; null when the scout resolved none. Never the message's own word ("demain"): it reads wrong as soon
 * as the day has passed.
 */
export function dueDay(due: string | null): string | null {
  if (due === null) {
    return null;
  }
  const date = /^(\d{4})-(\d{2})-(\d{2})$/.exec(due);
  if (date !== null) {
    const day = new Date(Number(date[1]), Number(date[2]) - 1, Number(date[3]));
    return day.toLocaleDateString(locale(), { day: "numeric", month: "short" });
  }
  const ms = Date.parse(due);
  return Number.isNaN(ms) ? null : `${dayOf(ms / 1000)}, ${clockTime(ms)}`;
}

/** An event's time as the reader's locale writes it: "Thu, Dec 3, 14:00–15:00"; null without a start. */
export function when(e: {
  readonly start?: string | null | undefined;
  readonly end?: string | null | undefined;
}): string | null {
  if (e.start === undefined || e.start === null || e.start === "") {
    return null;
  }
  const start = new Date(e.start);
  if (Number.isNaN(start.getTime())) {
    return e.start;
  }
  const day = (d: Date) =>
    d.toLocaleDateString(locale(), { day: "numeric", month: "short", weekday: "short" });
  const time = (d: Date) => d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
  const end = e.end === undefined || e.end === null || e.end === "" ? null : new Date(e.end);
  if (end === null || Number.isNaN(end.getTime())) {
    return `${day(start)}, ${time(start)}`;
  }
  return end.toDateString() === start.toDateString()
    ? `${day(start)}, ${time(start)}–${time(end)}`
    : `${day(start)}, ${time(start)} – ${day(end)}, ${time(end)}`;
}

/** The event a scout read (`current`), as typed fields and its link; its absent fields null. */
export function readEvent(
  current: Followup["current"],
): (EventFields & { readonly link: string | null }) | null {
  if (current === null) {
    return null;
  }
  const text = (key: string) => {
    const v = current[key];
    return typeof v === "string" && v !== "" ? v : null;
  };
  return {
    attendees: Array.isArray(current.attendees)
      ? current.attendees.filter((a): a is string => typeof a === "string")
      : [],
    description: text("description"),
    end: text("end"),
    link: text("link"),
    location: text("location"),
    start: text("start"),
    timezone: text("timezone"),
    title: text("title"),
  };
}

/** One line of an event or of a change: its name, and its value before (an update's) and after. */
export type Line = {
  readonly label: string;
  readonly before?: string | null;
  readonly after: string | null;
};

/** An event's lines, in the order a calendar shows them; the empty ones left out. */
export function eventLines(e: EventFields): Line[] {
  return [
    { after: e.title, label: followupsText("title") },
    { after: when(e), label: followupsText("when") },
    { after: e.location, label: followupsText("where") },
    { after: e.attendees.join(", "), label: followupsText("guests") },
    { after: e.description, label: followupsText("notes") },
  ].filter((l) => l.after !== null && l.after !== "");
}

/** An update's lines: each field the change names, as the event holds it now and as it will. */
export function changeLines(change: EventFields, current: EventFields | null): Line[] {
  const lines: Line[] = [];
  if (change.title !== null) {
    lines.push({
      after: change.title,
      before: current?.title ?? null,
      label: followupsText("title"),
    });
  }
  if (change.start !== null || change.end !== null) {
    lines.push({
      after: when({ end: change.end ?? current?.end, start: change.start ?? current?.start }),
      before: current === null ? null : when(current),
      label: followupsText("when"),
    });
  }
  if (change.location !== null) {
    lines.push({
      after: change.location,
      before: current?.location ?? null,
      label: followupsText("where"),
    });
  }
  if (change.attendees.length > 0) {
    lines.push({
      after: change.attendees.join(", "),
      before: current?.attendees.join(", ") || null,
      label: followupsText("guests"),
    });
  }
  if (change.description !== null) {
    lines.push({
      after: change.description,
      before: current?.description ?? null,
      label: followupsText("notes"),
    });
  }
  return lines;
}

/** What a done follow-up did, as one line; its link when it has one. */
export function outcome(f: Followup): { readonly text: string; readonly link: string | null } {
  const result = f.result ?? {};
  if (f.kind === "calendar") {
    const link = typeof result.link === "string" ? result.link : null;
    return {
      link,
      text: followupsText(
        f.calendar?.op === "delete"
          ? "eventDeleted"
          : f.calendar?.op === "update"
            ? "eventUpdated"
            : "eventCreated",
        { calendar: calendarName(f) },
      ),
    };
  }
  if (f.kind === "commitment" && typeof result.own === "string") {
    return { link: null, text: followupsText("ownReply") };
  }
  const channel = sourceLabel(f.target.channel);
  if (f.kind === "done") {
    return {
      link: null,
      text:
        result.copied === true
          ? followupsText("doneCopied", { channel })
          : followupsText("toldDone", { to: destination(f) }),
    };
  }
  const answered = followupsText(
    f.kind === "commitment"
      ? f.answer === "no"
        ? "refused"
        : "accepted"
      : f.answer === "no"
        ? "answeredNo"
        : "answeredYes",
  );
  return {
    link: null,
    text:
      result.copied === true
        ? followupsText("copied", { answered, channel })
        : followupsText("sent", { answered, to: destination(f) }),
  };
}

/** Accepting a commitment: a short acknowledgement sent at once, the todo in progress, committed. */
export function acceptFollowup(f: Followup, project: string): Act {
  return {
    failed: followupsText("accept"),
    label: followupsText("acceptedSent", { to: destination(f) }),
    pending: followupsText("sendingAck"),
    run: () => writeFollowupAccept(project, f.id),
  };
}

/** Setting one follow-up aside: nothing is sent or changed. */
export function dismissFollowup(f: Followup, project: string): Act {
  return {
    failed: followupsText("dismissFailed"),
    label: followupsText("dismissed"),
    run: () => writeFollowupDismiss(project, f.id),
  };
}

/** A normal form for comparing a todo's title with a follow-up's ask: case, spacing and a closing full stop ignored. */
function plain(text: string): string {
  return text.trim().replace(/\s+/gu, " ").replace(/[.!]$/u, "").toLowerCase();
}

/** Whether a follow-up's `ask` only repeats the todo's `title`: the panel already says it, so the follow-up need not. */
export function repeatsTitle(ask: string, title: string): boolean {
  return plain(ask) === plain(title);
}
