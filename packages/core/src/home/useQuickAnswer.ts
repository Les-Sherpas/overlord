import type { AskJson } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useState } from "react";
import { reasonParts } from "../notify/words";
import { usePanel } from "../panel/context";
import { answerAskOrThrow } from "./answerAsk";
import { type QuickChoice, quickChoices } from "./needs";
import { quickAnswerText } from "./quickAnswer.i18n";

/** What a refused answer says beside the ask: the choice, then the reason when it reads as words. */
export function refusedLine(choice: string, error: unknown): string {
  const { body } = reasonParts(messageOf(error));
  return body === undefined
    ? quickAnswerText("refused", { choice })
    : quickAnswerText("refusedBecause", { choice, reason: body });
}

/**
 * An ask's one-tap answers, when a plain choice offers them (null sends it to the dialog), and the send of one: the
 * reply goes to the ask's session under a toast. A refusal is said in `failure`, for the caller to draw beside the
 * buttons the owner's thumb is on, not in a toast at the top of the screen and a count in the bell; the next send
 * clears it. `onAnswered` runs once the reply went, for the caller to move the focus off the buttons its row is about to lose.
 */
export function useQuickAnswer(
  ask: AskJson,
  onAnswered?: () => void,
): {
  readonly choices: readonly QuickChoice[] | null;
  readonly failure: string | null;
  readonly send: (choice: QuickChoice) => void;
} {
  const { act } = usePanel();
  const [failure, setFailure] = useState<string | null>(null);
  const send = (choice: QuickChoice) => {
    setFailure(null);
    act({
      inline: true,
      label: quickAnswerText("answered", { choice: choice.label, session: ask.session }),
      pending: quickAnswerText("sending", { choice: choice.label, session: ask.session }),
      run: async () => {
        try {
          await answerAskOrThrow(ask, {
            data: choice.data,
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
  return { choices: quickChoices(ask.html), failure, send };
}
