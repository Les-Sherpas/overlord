import type { SessionStatus } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { chatText } from "./chat.i18n";

/** `sessionStatusQuery`'s answer: null is "not running". */
type Status = SessionStatus | null;

/** Why the composer cannot send, from the session's status; null when it can. */
export function notReady(
  session: string,
  status: Status | undefined,
  error: unknown,
): string | null {
  if (error !== null) {
    return chatText("notReadyCantRead", { reason: messageOf(error), session });
  }
  if (status === undefined) {
    return chatText("notReadyReading", { session });
  }
  if (status === null || !status.running) {
    return chatText("notReadyDraft");
  }
  return status.ready ? null : chatText("notReadyStarting", { session });
}
