import { postApiAsksByIdAnswer } from "../client/sdk.gen";

/** What the owner sends for an ask: the form's data, the answers in words, or a decline (`cancelled`). */
export type AskAnswerBody = NonNullable<Parameters<typeof postApiAsksByIdAnswer>[0]["body"]>;

/** A failed reply: overlordd's `{error}` body and the HTTP status, or what was thrown with no response (status null). */
export type AskAnswerFailure = { readonly error: unknown; readonly status: number | null };

/** overlordd took the reply (`ok`, with its answer), or refused or never answered it (`failure`). */
export type AskAnswerOutcome =
  | { readonly ok: true; readonly data: unknown }
  | { readonly ok: false; readonly failure: AskAnswerFailure };

/** Sends `body` as the reply to ask `id`; a refusal and a failed request both come back as a `failure`, never a throw. */
export async function answerAsk(id: number, body: AskAnswerBody): Promise<AskAnswerOutcome> {
  try {
    const out = await postApiAsksByIdAnswer({ body, path: { id } });
    return out.error === undefined
      ? { data: out.data, ok: true }
      : { failure: { error: out.error, status: out.response?.status ?? null }, ok: false };
  } catch (thrown) {
    return { failure: { error: thrown, status: null }, ok: false };
  }
}
