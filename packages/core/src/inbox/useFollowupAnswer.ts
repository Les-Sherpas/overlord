import type { Followup } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  useRefreshTodos,
  writeFollowupDraft,
  writeFollowupSend,
} from "@overlord/api/inbox/followupWrites";
import { useEffect, useRef, useState } from "react";
import { usePanel } from "../panel/context";
import { sourceLabel } from "../sources";
import { type Answer, destination } from "./followups";
import { followupAnswerText } from "./useFollowupAnswer.i18n";

export type AnswerPhase = "reason" | "drafting" | "editing" | "sending";

/** What the view tells the owner once an answer went out: said as sent, or handed back to copy where it can't be sent. */
export type AnswerSent =
  | { readonly sent: string }
  | {
      /** The text to copy, what to say once copied, and what to say when it could not be. */
      readonly copy: { readonly text: string; readonly done: string; readonly failed: string };
    };

/**
 * An answer, from draft to sent: a refusal first asks why; the answer is drafted in the user's voice, shown with whom it goes
 * to and where, edited, and sent only on Send. Telling a commitment's person it is done (`answer` done) drafts on the
 * commitment and sends the done reply it made (`reply`, an unsent one picked up where it was left).
 */
export function useFollowupAnswer({
  f,
  answer,
  reply,
  onSent,
}: {
  readonly f: Followup;
  readonly answer: Answer;
  readonly reply?: Followup | undefined;
  readonly onSent: (sent: AnswerSent) => void;
}) {
  const { project } = usePanel();
  const refresh = useRefreshTodos(project);
  const telling = answer === "done";
  const refusal = f.kind === "commitment" && !telling;
  const held = telling
    ? (reply?.draft ?? null)
    : f.answer === answer && f.draft !== null
      ? f.draft
      : null;
  const [replyId, setReplyId] = useState<number | undefined>(reply?.id);
  const [phase, setPhase] = useState<AnswerPhase>(
    held !== null ? "editing" : refusal ? "reason" : "drafting",
  );
  const [body, setBody] = useState(held ?? "");
  const [reason, setReason] = useState(f.comment ?? "");
  const [recipient, setRecipient] = useState<string | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const started = useRef(false);

  const draft = (comment?: string) => {
    started.current = true;
    setPhase("drafting");
    setError(null);
    writeFollowupDraft(project, f.id, {
      answer,
      ...(comment === undefined || comment === "" ? {} : { comment }),
    }).then(
      ({ data }) => {
        setBody(data.followup.draft ?? "");
        setRecipient(data.target.recipient);
        setReplyId(data.followup.id);
        setPhase("editing");
      },
      (e: unknown) => {
        setError(followupAnswerText("draftFailed", { error: messageOf(e) }));
        setPhase(refusal ? "reason" : "editing");
      },
    );
  };

  useEffect(() => {
    if (phase === "drafting" && !started.current) {
      draft();
    }
  });

  const send = () => {
    const text = body.trim();
    if (text === "") {
      setError(followupAnswerText("empty"));
      return;
    }
    setPhase("sending");
    setError(null);
    writeFollowupSend(project, telling ? (replyId ?? f.id) : f.id, {
      answer: telling ? "yes" : answer,
      body: text,
    }).then(
      ({ data }) => {
        if (data.body === undefined) {
          onSent({ sent: followupAnswerText("sentTo", { to: destination(f, recipient) }) });
        } else {
          const channel = sourceLabel(f.target.channel);
          const why = data.reason ?? followupAnswerText("cannotSend", { channel });
          onSent({
            copy: {
              done: followupAnswerText("copied", { channel, why }),
              failed: followupAnswerText("notCopied", { why }),
              text: data.body,
            },
          });
        }
        void refresh();
      },
      (e: unknown) => {
        setError(followupAnswerText("sendFailed", { error: messageOf(e) }));
        setPhase("editing");
      },
    );
  };

  return {
    body,
    draft,
    error,
    /** Back to the refusal's reason, or a new draft of any other answer. */
    redraft: () => (refusal ? setPhase("reason") : draft()),
    phase,
    reason,
    recipient,
    send,
    setBody,
    setReason,
    telling,
    title: followupAnswerText(
      telling
        ? "tellDone"
        : f.kind === "commitment"
          ? "refuse"
          : answer === "yes"
            ? "answerYes"
            : "answerNo",
    ),
  };
}
