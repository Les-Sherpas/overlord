import type { TodoListed } from "@overlord/api/client/types.gen";
import { doneReply, type Opening, shownFollowups } from "@overlord/core/inbox/followups";
import { Dialog, DialogContent } from "@/components/molecules/Dialog";
import { AnswerBody } from "./AnswerBody";
import { CalendarBody } from "./CalendarBody";

/**
 * The dialog that carries out one of the todo's follow-ups (`opening`) once the user confirms it: an answer to check and
 * send, a calendar change, or the message telling a commitment's person it is done. Nothing when it is gone.
 */
export function FollowupDialog({
  todo,
  opening,
  onClose,
}: {
  readonly todo: TodoListed;
  readonly opening: Opening;
  readonly onClose: () => void;
}) {
  const followup = shownFollowups(todo).find((shown) => shown.id === opening.id);
  if (followup === undefined) {
    return null;
  }
  const answer = opening.answer;
  return (
    <Dialog onOpenChange={(open) => (open ? null : onClose())} open>
      <DialogContent className="max-h-[calc(100dvh-2rem)] overflow-y-auto max-sm:top-0 max-sm:left-0 max-sm:max-h-dvh max-sm:max-w-none max-sm:translate-x-0 max-sm:translate-y-0 max-sm:content-start max-sm:rounded-none sm:max-w-lg">
        {followup.kind === "calendar" ? (
          <CalendarBody followup={followup} onClose={onClose} />
        ) : (
          <AnswerBody
            answer={answer ?? "yes"}
            followup={followup}
            onClose={onClose}
            reply={answer === "done" ? doneReply(todo) : undefined}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}
