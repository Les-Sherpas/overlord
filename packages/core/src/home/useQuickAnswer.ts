import type { AskJson } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useState } from "react";
import { reasonParts } from "../notify/words";
import { usePanel } from "../panel/context";
import { answerAskOrThrow } from "./answerAsk";
import { askChoices, type QuickChoice } from "./needs";

/** What a refused answer says beside the ask: the choice, then the reason when it reads as words. */
export function refusedLine(choice: string, error: unknown): string {
  const { body } = reasonParts(messageOf(error));
  return body === undefined ? `Couldn't send “${choice}”.` : `Couldn't send “${choice}”: ${body}`;
}

/**
 * An ask's one-tap answers, when a card or a plain choice offers them (null: the form is answered in full), and the send
 * of one: the reply goes to the ask's session under a toast. A card's `note`, when not blank, goes with its button
 * (`card_answer_text` reads `data.note`). A refusal is said in `failure`, for the caller to draw beside the buttons the
 * owner's thumb is on, not in a toast at the top of the screen and a count in the bell; the next send clears it.
 * `onAnswered` runs once the reply went, for the caller to move the focus off the buttons its row is about to lose.
 */
export function useQuickAnswer(
  ask: AskJson,
  onAnswered?: () => void,
): {
  readonly choices: readonly QuickChoice[] | null;
  readonly failure: string | null;
  readonly send: (choice: QuickChoice, note?: string) => void;
  /** Ends the ask unanswered: the session gets no answer and stops waiting. */
  readonly decline: () => void;
} {
  const { act } = usePanel();
  const [failure, setFailure] = useState<string | null>(null);
  const send = (choice: QuickChoice, note = "") => {
    setFailure(null);
    const said = note.trim();
    act({
      inline: true,
      label: `Answered ${ask.session}: ${choice.label}`,
      pending: `Sending “${choice.label}” to ${ask.session}…`,
      run: async () => {
        try {
          await answerAskOrThrow(ask, {
            data: said === "" ? choice.data : { ...choice.data, note: said },
            ...(ask.call == null ? {} : { lines: choice.lines }),
          });
        } catch (error) {
          setFailure(refusedLine(choice.label, error));
          throw error;
        }
        onAnswered?.();
      },
    });
  };
  const decline = () => {
    setFailure(null);
    act({
      inline: true,
      label: `Declined ${ask.session}'s ask`,
      pending: `Declining ${ask.session}'s ask…`,
      run: async () => {
        try {
          await answerAskOrThrow(ask, { cancelled: true });
        } catch (error) {
          setFailure(refusedLine("Decline", error));
          throw error;
        }
        onAnswered?.();
      },
    });
  };
  return { choices: askChoices(ask), decline, failure, send };
}
