import {
  postApiSessionsByIdAbort,
  postApiSessionsByIdPrompt,
  postApiSessionsByIdSteer,
  postApiTicketsBySlugAside,
  postApiTicketsBySlugDeallocate,
  postApiTicketsBySlugDelete,
} from "../client/sdk.gen";
import type { AsideBody } from "../client/types.gen";

/** Straight into `session`'s turn, past the main session. */
export function steerSession(project: string, session: string, text: string) {
  return postApiSessionsByIdSteer({
    body: { text },
    path: { id: session },
    query: { project },
    throwOnError: true,
  });
}

/** `session` stops what it is doing right now, mid-step. */
export function abortSession(project: string, session: string) {
  return postApiSessionsByIdAbort({
    body: {},
    path: { id: session },
    query: { project },
    throwOnError: true,
  });
}

/** `message` for `session`, delivered after its current turn. */
export function promptSession(project: string, session: string, message: string) {
  return postApiSessionsByIdPrompt({
    body: { message, streamingBehavior: "followUp" },
    path: { id: session },
    query: { project },
    throwOnError: true,
  });
}

/** An `aside`: one `[panel] <action> <slug>: …` notice to the main session, nothing written. */
export function asideTicket(
  project: string,
  slug: string,
  action: AsideBody["action"],
  text?: string,
) {
  return postApiTicketsBySlugAside({
    body: text === undefined ? { action } : { action, text },
    path: { slug },
    query: { project },
    throwOnError: true,
  });
}

/** The session lets go of ticket `slug`; the ticket stays open with no session. */
export function deallocateTicket(project: string, slug: string) {
  return postApiTicketsBySlugDeallocate({ path: { slug }, query: { project }, throwOnError: true });
}

/** Deletes ticket `slug`: its row and history go, its session is stopped and released. */
export function deleteTicket(project: string, slug: string) {
  return postApiTicketsBySlugDelete({ path: { slug }, query: { project }, throwOnError: true });
}
