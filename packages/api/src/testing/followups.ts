import type { EventFields, Followup } from "@overlord/api/client/types.gen";

/** The fixtures' todo: the follow-ups below cite its message. */
const TODO_ID = "T1";

/** A change that names no field. */
export const NO_EVENT: EventFields = {
  attendees: [],
  description: null,
  end: null,
  location: null,
  start: null,
  timezone: null,
  title: null,
};

/** A follow-up of `kind` as overlordd lists it, open, citing Bob's Slack message. */
export function followup(patch: Partial<Followup> & Pick<Followup, "kind">): Followup {
  return {
    answer: null,
    calendar: null,
    comment: null,
    commitment: null,
    created_ts: 1_800_000_000,
    current: null,
    decision: null,
    dispatched_ts: null,
    draft: null,
    error: null,
    event_id: null,
    id: 7,
    result: null,
    scout: "overlord",
    state: "open",
    target: {
      channel: "slack",
      chat: null,
      msg_id: "C1/1700.1",
      msg_ts: 1_800_000_000,
      permalink: null,
      sender: "Bob Chen",
    },
    todo_id: TODO_ID,
    updated_ts: 1_800_000_000,
    ...patch,
  };
}

export const DECISION = followup({
  decision: {
    no: "No, not this week: ask Marina.",
    question: "Review Bob's PR #4650?",
    yes: "Yes, I'll review it today.",
  },
  kind: "decision",
});

export const CREATE = followup({
  calendar: {
    calendar: "work",
    event: {
      ...NO_EVENT,
      attendees: ["bob@example.com"],
      end: "2026-12-03T15:00:00+01:00",
      start: "2026-12-03T14:00:00+01:00",
      timezone: "Europe/Paris",
      title: "Sync on PR #4650",
    },
    match: null,
    op: "create",
  },
  kind: "calendar",
});

export const UPDATE = followup({
  calendar: {
    calendar: "perso",
    event: { ...NO_EVENT, end: "2026-12-04T11:00:00+01:00", start: "2026-12-04T10:00:00+01:00" },
    match: { start: "2026-12-03T10:00:00+01:00", title: "Dentist" },
    op: "update",
  },
  kind: "calendar",
});

export const COMMITMENT = followup({
  commitment: {
    ask: "Prepare the demo deck",
    deadline: "Friday",
    due: "2026-12-04",
    language: "fr",
    origin: "asked",
    to: null,
  },
  kind: "commitment",
});

/** A commitment the user made in their own WhatsApp message to Marina: done at once, nothing to answer. */
export const OWN_COMMITMENT = followup({
  commitment: {
    ask: "Find the croquettes cheaper, in bulk",
    deadline: "demain",
    due: "2026-11-29",
    language: "fr",
    origin: "made",
    to: "Marina",
  },
  id: 9,
  kind: "commitment",
  state: "done",
  target: {
    channel: "whatsapp",
    chat: "Marina",
    msg_id: "WA1",
    msg_ts: 1_795_860_000,
    permalink: null,
    sender: "the user",
  },
});
