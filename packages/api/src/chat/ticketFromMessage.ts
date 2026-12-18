import { postApiSessionsByIdTicketFromMessage } from "../client/sdk.gen";
import type { TicketFromMessageBody } from "../client/types.gen";

/** `POST /api/sessions/:id/ticket-from-message`: starts a ticket seeded with one chat message of `session`; answers the ticket and its session. */
export function ticketFromMessage(project: string, session: string, body: TicketFromMessageBody) {
  return postApiSessionsByIdTicketFromMessage({
    body,
    path: { id: session },
    query: { project },
    throwOnError: true,
  });
}
