import { type AskAnswerBody, answerAsk } from "@overlord/api/asks/answer";
import { useState } from "react";
import type { ActionCard } from "../chat/action-card";
import { type AskPart, answerLines, formData } from "./parseForm";
import { type ReplyTrouble, replyTrouble } from "./replyTrouble";

/** The ask a form answers, as `/api/snapshot` lists it. */
export type PendingAsk = {
  readonly id: number;
  readonly session: string;
  readonly html: string;
  readonly created?: string | null;
  /** The main session's `ask` tool call it came from; none for a child's blocking form. */
  readonly call?: string | null;
  /** The `card` tool's action card this row holds; its `html` is then the buttons as a form. */
  readonly card?: ActionCard | undefined;
};

/** True when `part` holds an answer the owner gave or kept: a preset select left untouched is no answer yet. */
export function answered(part: AskPart): boolean {
  switch (part.kind) {
    case "prose":
    case "hidden":
      return false;
    case "card":
      return part.value !== null;
    case "choice":
      return (
        (part.preset !== true && part.choices.some((c) => c.checked && c.value !== "")) ||
        (part.other?.checked === true && part.other.text.trim() !== "")
      );
    default:
      return part.value.trim() !== "";
  }
}

/**
 * The reply to `ask` from its parts: the form data, and for the lead's own `ask` the answers in words, which her
 * message carries above the data.
 */
export function replyOf(ask: PendingAsk, parts: readonly AskPart[]): AskAnswerBody {
  const data = formData(parts.filter((part) => part.kind !== "prose"));
  return ask.call == null ? { data } : { data, lines: answerLines(parts) };
}

type ReplyKind = "answer" | "decline";

/** A panel action, as far as an ask's reply drives it: its words, and the request it runs. */
export type ReplyAct = {
  readonly inline: true;
  readonly label: string;
  readonly pending: string;
  readonly run: () => Promise<unknown>;
};

/**
 * The reply's way to overlordd, through the panel's `act`: which reply is in flight, and why the last one failed.
 * `onTaken` follows a reply overlordd took.
 */
export function useAskReply(ask: PendingAsk, act: (a: ReplyAct) => void, onTaken: () => void) {
  const [sending, setSending] = useState<ReplyKind | null>(null);
  const [trouble, setTrouble] = useState<ReplyTrouble | null>(null);
  const send = (kind: ReplyKind, body: AskAnswerBody) =>
    act({
      inline: true,
      label: kind === "answer" ? `Answered ${ask.session}'s ask` : `Declined ${ask.session}'s ask`,
      pending:
        kind === "answer"
          ? `Sending your answer to ${ask.session}…`
          : `Declining ${ask.session}'s ask…`,
      run: async () => {
        setSending(kind);
        setTrouble(null);
        const outcome = await answerAsk(ask.id, body);
        setSending(null);
        if (outcome.ok) {
          onTaken();
          return outcome.data;
        }
        setTrouble(replyTrouble(outcome.failure, ask.session));
        // The panel's action fails, so its pending toast leaves; the dialog's alert says why.
        throw outcome.failure.error;
      },
    });
  return { send, sending, trouble };
}
