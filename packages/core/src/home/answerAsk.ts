import { type AskAnswerBody, answerAsk } from "@overlord/api/asks/answer";
import type { AskJson } from "@overlord/api/client/types.gen";
import { replyTrouble } from "../asks/replyTrouble";

/** Sends `body` to the ask's session (an answer, or its dismissal); a refusal throws what the session's state makes of it. */
export async function answerAskOrThrow(
  ask: Pick<AskJson, "id" | "session">,
  body: AskAnswerBody,
): Promise<void> {
  const outcome = await answerAsk(ask.id, body);
  if (!outcome.ok) {
    throw new Error(replyTrouble(outcome.failure, ask.session).text);
  }
}
