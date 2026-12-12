import type { AskAnswerFailure } from "@overlord/api/asks/answer";

/**
 * Why a reply to an ask did not go through, in the owner's words. overlordd settles the ask before it hands the reply
 * on (`answer_ask`, `crates/overlord/src/api/actions.rs`): a refusal before that point (the ask already settled or missing, a bad
 * request, an expired sign-in) means the reply was not taken, `sent` "no"; a 409 or 503 past it means handing it on
 * failed and overlordd closed the ask as `gone`, "undelivered". "unknown" when no answer came back or the server failed
 * (unreachable, a response that could not be read, a 5xx): the reply may have arrived, so the dialog must not claim
 * it was not sent.
 */
export type ReplyTrouble = {
  readonly sent: "no" | "undelivered" | "unknown";
  readonly title: string;
  readonly text: string;
};

/** overlordd's refusal of an ask that is no longer pending, as `answerAsk` words it. */
const SETTLED = /^ask \d+ is (\w+)$/u;

/** What the owner reads for `state`, the ask's state that made overlordd refuse the reply. */
function settledAs(session: string, state: string): string {
  switch (state) {
    case "answered":
      return `${session}'s ask was already answered, so this reply was not sent.`;
    case "cancelled":
      return `${session}'s ask was already declined, so this reply was not sent.`;
    case "gone":
      return `${session} is no longer waiting on this ask, so this reply was not sent.`;
    default:
      return `${session}'s ask could not take a reply just now, so this one was not sent.`;
  }
}

/** `failure`, read for `session`'s ask. */
export function replyTrouble(
  { error: body, status }: AskAnswerFailure,
  session: string,
): ReplyTrouble {
  const kept = "Not sent; your answers are still here.";
  const error =
    typeof body === "object" && body !== null && "error" in body && typeof body.error === "string"
      ? body.error
      : null;
  const settled = error === null ? null : SETTLED.exec(error);
  if (settled !== null) {
    return { sent: "no", text: settledAs(session, settled[1] ?? ""), title: kept };
  }
  if (status === 404) {
    return {
      sent: "no",
      text: `${session}'s ask no longer exists, so this reply was not sent.`,
      title: kept,
    };
  }
  if (status === 409 || status === 503) {
    return {
      sent: "undelivered",
      text: `The server took the reply but could not pass it on to ${session}${error === null ? "" : ` (${error})`}, so ${session}'s ask closed without an answer.`,
      title: "Not delivered.",
    };
  }
  if (status === 401 || status === 403) {
    return {
      sent: "no",
      text: "Your sign-in has expired or was refused. Sign in again, then reopen the ask: your answers wait in it.",
      title: kept,
    };
  }
  if (status !== null && status < 500) {
    return {
      sent: "no",
      text: `The server refused the reply${error === null ? "." : `: ${error}`}`,
      title: kept,
    };
  }
  const why =
    status !== null
      ? "The server failed while handling the reply"
      : body instanceof TypeError
        ? "The server could not be reached"
        : "The server's response could not be read";
  return {
    sent: "unknown",
    text: `${why}, so it is unclear whether ${session} got the reply. If the ask is still waiting, send again.`,
    title: "No word back; your answers are still here.",
  };
}
