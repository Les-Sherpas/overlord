import type { SessionStatus } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";

/** `sessionStatusQuery`'s answer: null is "not running". */
type Status = SessionStatus | null;

/** Why the composer cannot send, from the session's status; null when it can. */
export function notReady(
  session: string,
  status: Status | undefined,
  error: unknown,
): string | null {
  if (error !== null) {
    return `Can't read ${session}'s status: ${messageOf(error)}. Retrying every few seconds.`;
  }
  if (status === undefined) {
    return `Reading ${session}'s status…`;
  }
  if (status === null || !status.running) {
    return `${session} stopped, so nothing can be sent. You can still write a draft.`;
  }
  return status.ready ? null : `${session} is starting; it takes messages once it is ready.`;
}
