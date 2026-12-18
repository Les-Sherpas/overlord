import type { Followup } from "@overlord/api/client/types.gen";
import { type Answer, destination } from "@overlord/core/inbox/followups";
import { type AnswerSent, useFollowupAnswer } from "@overlord/core/inbox/useFollowupAnswer";
import { titleAndBody } from "@overlord/core/notify/words";
import { RotateCcwIcon } from "lucide-react";
import { useId } from "react";
import { Alert, AlertDescription } from "@/components/atoms/Alert";
import { Button } from "@/components/atoms/Button";
import { Spinner } from "@/components/atoms/Spinner";
import { Textarea } from "@/components/atoms/Textarea";
import {
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/molecules/Dialog";
import { copyText } from "@/lib/copy";
import { isSendChord, SEND_SHORTCUT } from "@/lib/keys";
import { postNotice } from "@/lib/notify";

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
            Why, in your words (optional)
          </label>
          <Textarea
            autoFocus
            id={bodyId}
            onChange={(e) => setReason(e.target.value)}
            placeholder="No room this sprint"
            rows={3}
            value={reason}
          />
        </div>
      ) : phase === "drafting" ? (
        <p className="flex items-center gap-2 text-muted-foreground" role="status">
          <Spinner aria-hidden="true" className="size-4" />
          Drafting in your voice…
        </p>
      ) : (
        <div className="flex flex-col gap-1.5">
          <label className="text-xs text-muted-foreground" htmlFor={bodyId}>
            To{" "}
            <span className="font-medium text-foreground">{destination(followup, recipient)}</span>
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
          Cancel
        </Button>
        {phase === "reason" ? (
          <Button onClick={() => draft(reason.trim())}>Draft the refusal</Button>
        ) : phase === "editing" || phase === "sending" ? (
          <>
            <Button disabled={phase === "sending"} onClick={redraft} variant="ghost">
              <RotateCcwIcon aria-hidden="true" data-icon="inline-start" />
              Redraft
            </Button>
            <Button disabled={phase === "sending"} onClick={send}>
              {phase === "sending" ? <Spinner aria-hidden="true" data-icon="inline-start" /> : null}
              Send
              <span className="text-xs opacity-70 max-sm:hidden">{SEND_SHORTCUT.shown}</span>
            </Button>
          </>
        ) : null}
      </DialogFooter>
    </>
  );
}
