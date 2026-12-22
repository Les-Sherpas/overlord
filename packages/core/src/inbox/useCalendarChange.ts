import type { Followup } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  useRefreshTodos,
  writeFollowupApply,
  writeFollowupLookup,
} from "@overlord/api/inbox/followupWrites";
import { useEffect, useRef, useState } from "react";
import { useNowEvery } from "../now";
import { usePanel } from "../panel/context";
import { word } from "../vocab";
import {
  calendarName,
  changeLines,
  eventLines,
  type Line,
  NO_EVENT,
  readEvent,
  STALL_STEP_MS,
  stalled,
} from "./followups";

function canConfirmCreate(state: Followup["state"], canRetry: boolean): boolean {
  return state === "open" || state === "failed" || canRetry;
}

/**
 * A calendar change, from the event to Confirm: a create shows the new event; an update or a delete first has overlord
 * find the event (the dialog may close meanwhile: the panel shows when it is found), then shows the change or the event
 * to delete. Confirm has overlord make it, and `onOrdered` says what was ordered.
 */
export function useCalendarChange(f: Followup, onOrdered: (message: string) => void) {
  const { project, vocab } = usePanel();
  const refresh = useRefreshTodos(project);
  const now = useNowEvery(STALL_STEP_MS);
  const spec = f.calendar;
  const op = spec?.op ?? "create";
  const current = readEvent(f.current);
  const attendees = [...(spec?.event.attendees ?? []), ...(current?.attendees ?? [])];
  const [notify, setNotify] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const asked = useRef(false);

  const lookUp = () => {
    setError(null);
    setBusy(true);
    writeFollowupLookup(project, f.id)
      .then(
        () => refresh(),
        (e: unknown) => setError(`Couldn't ask overlord to find the event: ${messageOf(e)}`),
      )
      .finally(() => setBusy(false));
  };

  // An update or a delete shows the event as it is: overlord finds it as the dialog opens.
  const canRetry = stalled(f, now);
  const needsLookup = op !== "create" && (f.state === "open" || canRetry);
  useEffect(() => {
    if (needsLookup && !asked.current) {
      asked.current = true;
      lookUp();
    }
  });

  const confirm = () => {
    setError(null);
    setBusy(true);
    writeFollowupApply(project, f.id, { notify: attendees.length > 0 && notify }).then(
      ({ data }) => {
        onOrdered(
          `${word(vocab, data.scout ?? "overlord", { sentence: true })} is making the change on your ${calendarName(f)}`,
        );
        void refresh();
      },
      (e: unknown) => {
        setError(`Couldn't order the change: ${messageOf(e)}`);
        setBusy(false);
      },
    );
  };

  const event = spec?.event ?? NO_EVENT;
  const shown: { readonly diff: boolean; readonly lines: readonly Line[] } =
    op === "create"
      ? { diff: false, lines: eventLines(event) }
      : op === "update"
        ? { diff: true, lines: changeLines(event, current) }
        : { diff: false, lines: current === null ? [] : eventLines(current) };
  return {
    attendees,
    busy,
    confirm,
    error,
    /** The event is being found: the dialog says so, and may close meanwhile. */
    looking: op !== "create" && (f.state === "looking" || (busy && f.state !== "ready")),
    lookUp,
    notify,
    op,
    ready: op === "create" ? canConfirmCreate(f.state, canRetry) : f.state === "ready",
    setNotify,
    shown,
  };
}
