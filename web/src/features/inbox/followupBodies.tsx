/** The two bodies of a follow-up's dialog: an answer drafted and sent, and a calendar change read and applied. */
import type { Followup } from "@overlord/api/client/types.gen";
import {
  type Answer,
  calendarName,
  calendarVerb,
  destination,
  type Line,
} from "@overlord/core/inbox/followups";
import { useCalendarChange } from "@overlord/core/inbox/useCalendarChange";
import { type AnswerSent, useFollowupAnswer } from "@overlord/core/inbox/useFollowupAnswer";
import { titleAndBody } from "@overlord/core/notify/words";
import { usePanel } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { RotateCcwIcon } from "lucide-react";
import { useId } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Spinner } from "@/components/ui/spinner";
import { Textarea } from "@/components/ui/textarea";
import { copyText } from "@/lib/copy";
import { isSendChord, SEND_SHORTCUT } from "@/lib/keys";
import { postNotice } from "@/lib/notify";
import { followupBodiesText } from "./followupBodies.i18n";

/** What the owner is told once an answer went out: said as sent, or copied where overlord can't send. */
export function tellSent(sent: AnswerSent): void {
  if ("sent" in sent) {
    postNotice({ area: "Follow-ups", kind: "success", ...titleAndBody(sent.sent) });
    return;
  }
  const { text, done, failed } = sent.copy;
  void copyText(text).then(
    () => postNotice({ area: "Follow-ups", kind: "success", ...titleAndBody(done) }),
    () => postNotice({ area: "Follow-ups", kind: "warning", ...titleAndBody(failed) }),
  );
}

/**
 * An answer, from draft to sent: a refusal first asks why; the answer is drafted in the user's voice, shown with whom it goes
 * to and where, edited, and sent only on Send. Telling a commitment's person it is done (`answer` done) drafts on the
 * commitment and sends the done reply it made (`reply`, an unsent one picked up where it was left).
 */
export function AnswerBody({
  followup,
  answer,
  onClose,
  reply,
}: {
  readonly followup: Followup;
  readonly answer: Answer;
  readonly onClose: () => void;
  readonly reply?: Followup | undefined;
}) {
  const { body, draft, error, phase, reason, recipient, redraft, send, setBody, setReason, title } =
    useFollowupAnswer({
      answer,
      f: followup,
      onSent: (sent) => {
        tellSent(sent);
        onClose();
      },
      reply,
    });
  const bodyId = useId();
  const question =
    followup.kind === "commitment" ? followup.commitment?.ask : followup.decision?.question;
  return (
    <>
      <DialogHeader>
        <DialogTitle>{title}</DialogTitle>
        <DialogDescription className="text-pretty">{question}</DialogDescription>
      </DialogHeader>
      {phase === "reason" ? (
        <div className="flex flex-col gap-1.5">
          <label className="text-xs font-medium" htmlFor={bodyId}>
            {followupBodiesText("reasonLabel")}
          </label>
          <Textarea
            autoFocus
            id={bodyId}
            onChange={(e) => setReason(e.target.value)}
            placeholder={followupBodiesText("reasonExample")}
            rows={3}
            value={reason}
          />
        </div>
      ) : phase === "drafting" ? (
        <p className="flex items-center gap-2 text-muted-foreground" role="status">
          <Spinner aria-hidden="true" className="size-4" />
          {followupBodiesText("drafting")}
        </p>
      ) : (
        <div className="flex flex-col gap-1.5">
          <label className="text-xs text-muted-foreground" htmlFor={bodyId}>
            {followupBodiesText.rich("to", {
              who: () => (
                <span className="font-medium text-foreground">
                  {destination(followup, recipient)}
                </span>
              ),
            })}
          </label>
          <Textarea
            autoFocus
            className="min-h-32"
            disabled={phase === "sending"}
            id={bodyId}
            onChange={(e) => setBody(e.target.value)}
            onKeyDown={(e) => {
              if (isSendChord(e)) {
                e.preventDefault();
                send();
              }
            }}
            value={body}
          />
        </div>
      )}
      {error === null ? null : (
        <Alert variant="destructive">
          <AlertDescription className="[overflow-wrap:anywhere]">{error}</AlertDescription>
        </Alert>
      )}
      <DialogFooter>
        <Button onClick={onClose} variant="outline">
          {followupBodiesText("cancel")}
        </Button>
        {phase === "reason" ? (
          <Button onClick={() => draft(reason.trim())}>{followupBodiesText("draftRefusal")}</Button>
        ) : phase === "editing" || phase === "sending" ? (
          <>
            <Button disabled={phase === "sending"} onClick={redraft} variant="ghost">
              <RotateCcwIcon aria-hidden="true" data-icon="inline-start" />
              {followupBodiesText("redraft")}
            </Button>
            <Button disabled={phase === "sending"} onClick={send}>
              {phase === "sending" ? <Spinner aria-hidden="true" data-icon="inline-start" /> : null}
              {followupBodiesText("send")}
              <span className="text-xs opacity-70 max-sm:hidden">{SEND_SHORTCUT.shown}</span>
            </Button>
          </>
        ) : null}
      </DialogFooter>
    </>
  );
}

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
                <span className="sr-only">{followupBodiesText("now")}</span>
                {l.before ?? followupBodiesText("none")}
              </span>
            ) : null}
            <span>
              {diff ? <span className="sr-only">{followupBodiesText("after")}</span> : null}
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
    postNotice({ area: followupBodiesText("calendar"), kind: "success", title: message });
    onClose();
  });
  const { attendees, busy, confirm, error, looking, lookUp, notify, op, ready, setNotify, shown } =
    change;
  const notifyId = useId();
  return (
    <>
      <DialogHeader>
        <DialogTitle>{calendarVerb(op)}</DialogTitle>
        <DialogDescription>
          {followupBodiesText(
            op === "create" ? "createsEvent" : op === "update" ? "updatesEvent" : "deletesEvent",
            { calendar: calendarName(followup) },
          )}
        </DialogDescription>
      </DialogHeader>
      {looking ? (
        <p className="flex items-center gap-2 text-muted-foreground" role="status">
          <Spinner aria-hidden="true" className="size-4" />
          {followupBodiesText("finding", {
            calendar: calendarName(followup),
            scout: word(vocab, followup.scout ?? "overlord", { sentence: true }),
          })}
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
          {followupBodiesText(op === "delete" ? "notifyCancel" : "notifyInvite")}
        </label>
      ) : null}
      <DialogFooter>
        <Button onClick={onClose} variant="outline">
          {followupBodiesText(looking ? "close" : "cancel")}
        </Button>
        {op !== "create" && followup.state === "failed" ? (
          <Button disabled={busy} onClick={lookUp} variant="ghost">
            <RotateCcwIcon aria-hidden="true" data-icon="inline-start" />
            {followupBodiesText("lookAgain")}
          </Button>
        ) : null}
        {ready ? (
          <Button
            disabled={busy}
            onClick={confirm}
            // i18n-ignore: button variants
            variant={op === "delete" ? "destructive" : "default"}
          >
            {busy ? <Spinner aria-hidden="true" data-icon="inline-start" /> : null}
            {calendarVerb(op)}
          </Button>
        ) : null}
      </DialogFooter>
    </>
  );
}
