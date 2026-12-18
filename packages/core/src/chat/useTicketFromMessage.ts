import { ticketFromMessage } from "@overlord/api/chat/ticketFromMessage";
import type { TicketFromMessageBody } from "@overlord/api/client/types.gen";
import { useMutation } from "@tanstack/react-query";

/** Starts a ticket from one message of `session`; the change stream brings the new ticket into the lists. */
export function useTicketFromMessage(project: string, session: string) {
  return useMutation({
    mutationFn: async (body: TicketFromMessageBody) =>
      (await ticketFromMessage(project, session, body)).data,
  });
}
