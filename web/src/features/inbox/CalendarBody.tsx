import type { Followup } from "@overlord/api/client/types.gen";
import { CALENDAR_VERB, calendarName, type Line } from "@overlord/core/inbox/followups";
import { useCalendarChange } from "@overlord/core/inbox/useCalendarChange";
import { usePanel } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { RotateCcwIcon } from "lucide-react";
import { useId } from "react";
import { Alert, AlertDescription } from "@/components/atoms/Alert";
import { Button } from "@/components/atoms/Button";
import { Checkbox } from "@/components/atoms/Checkbox";
import { Spinner } from "@/components/atoms/Spinner";
import {
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/molecules/Dialog";
import { postNotice } from "@/lib/notify";

/** An event's lines, or a change's before and after. */
function Lines({ lines, diff }: { readonly lines: readonly Line[]; readonly diff: boolean }) {
  return (
    <dl className="grid grid-cols-[5rem_minmax(0,1fr)] gap-x-3 gap-y-2 rounded-lg border border-border p-3">
      {lines.map((l) => (
        <div className="contents" key={l.label}>
          <dt className="text-muted-foreground">{l.label}</dt>
          <dd className="flex flex-col gap-0.5 [overflow-wrap:anywhere]">
            {diff && l.before !== undefined ? (
              <span className="text-muted-foreground line-through decoration-muted-foreground/60">
                <span className="sr-only">Now: </span>
                {l.before ?? "(none)"}
              </span>
            ) : null}
            <span>
              {diff ? <span className="sr-only">After: </span> : null}
              {l.after}
            </span>
          </dd>
        </div>
      ))}
    </dl>
  );
}

/** A calendar change, from the event to Confirm (`useCalendarChange`), in the dialog. */
export function CalendarBody({
  followup,
  onClose,
}: {
  readonly followup: Followup;
  readonly onClose: () => void;
}) {
  const { vocab } = usePanel();
  const change = useCalendarChange(followup, (message) => {
    postNotice({ area: "Calendar", kind: "success", title: message });
    onClose();
  });
  const { attendees, busy, confirm, error, looking, lookUp, notify, op, ready, setNotify, shown } =
    change;
  const notifyId = useId();
  return (
    <>
      <DialogHeader>
        <DialogTitle>{CALENDAR_VERB[op]}</DialogTitle>
        <DialogDescription>
          {op === "create"
            ? `This event goes on your ${calendarName(followup)}.`
            : op === "update"
              ? `This changes the event on your ${calendarName(followup)}.`
              : `This deletes the event from your ${calendarName(followup)}.`}
        </DialogDescription>
      </DialogHeader>
      {looking ? (
        <p className="flex items-center gap-2 text-muted-foreground" role="status">
          <Spinner aria-hidden="true" className="size-4" />
          {word(vocab, followup.scout ?? "overlord", { sentence: true })} is finding the event on
          your {calendarName(followup)}. You can close this: the panel shows when it is found.
        </p>
      ) : ready && shown.lines.length > 0 ? (
        <Lines diff={shown.diff} lines={shown.lines} />
      ) : null}
      {followup.state === "failed" && followup.error !== null ? (
        <Alert variant="destructive">
          <AlertDescription className="[overflow-wrap:anywhere]">{followup.error}</AlertDescription>
        </Alert>
      ) : null}
      {error === null ? null : (
        <Alert variant="destructive">
          <AlertDescription className="[overflow-wrap:anywhere]">{error}</AlertDescription>
        </Alert>
      )}
      {ready && attendees.length > 0 ? (
        <label className="flex items-center gap-2" htmlFor={notifyId}>
          <Checkbox checked={notify} id={notifyId} onCheckedChange={(v) => setNotify(v === true)} />
          Send the guests Google’s {op === "delete" ? "cancellation" : "invitation"}
        </label>
      ) : null}
      <DialogFooter>
        <Button onClick={onClose} variant="outline">
          {looking ? "Close" : "Cancel"}
        </Button>
        {op !== "create" && followup.state === "failed" ? (
          <Button disabled={busy} onClick={lookUp} variant="ghost">
            <RotateCcwIcon aria-hidden="true" data-icon="inline-start" />
            Look again
          </Button>
        ) : null}
        {ready ? (
          <Button
            disabled={busy}
            onClick={confirm}
            variant={op === "delete" ? "destructive" : "default"}
          >
            {busy ? <Spinner aria-hidden="true" data-icon="inline-start" /> : null}
            {CALENDAR_VERB[op]}
          </Button>
        ) : null}
      </DialogFooter>
    </>
  );
}
