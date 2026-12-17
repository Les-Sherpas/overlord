import type { AskAnswerFailure } from "@overlord/api/asks/answer";
import { replyTroubleText } from "./replyTrouble.i18n";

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
      return replyTroubleText("alreadyAnswered", { session });
    case "cancelled":
      return replyTroubleText("alreadyDeclined", { session });
    case "gone":
      return replyTroubleText("gone", { session });
    default:
      return replyTroubleText("cannotTake", { session });
  }
}

/** `failure`, read for `session`'s ask. */
export function replyTrouble(
  { error: body, status }: AskAnswerFailure,
  session: string,
): ReplyTrouble {
  const kept = replyTroubleText("kept");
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
      text: replyTroubleText("missing", { session }),
      title: kept,
    };
  }
  if (status === 409 || status === 503) {
    return {
      sent: "undelivered",
      text:
        error === null
          ? replyTroubleText("undelivered", { session })
          : replyTroubleText("undeliveredWhy", { error, session }),
      title: replyTroubleText("notDelivered"),
    };
  }
  if (status === 401 || status === 403) {
    return {
      sent: "no",
      text: replyTroubleText("signIn"),
      title: kept,
    };
  }
  if (status !== null && status < 500) {
    return {
      sent: "no",
      text:
        error === null ? replyTroubleText("refused") : replyTroubleText("refusedWhy", { error }),
      title: kept,
    };
  }
  const why =
    status !== null
      ? replyTroubleText("failed")
      : replyTroubleText(body instanceof TypeError ? "unreachable" : "unreadable");
  return {
    sent: "unknown",
    text: replyTroubleText("unclear", { session, why }),
    title: replyTroubleText("noWord"),
  };
}
