import { useQueryClient } from "@tanstack/react-query";
import {
  postApiFollowupsByIdAccept,
  postApiFollowupsByIdApply,
  postApiFollowupsByIdDismiss,
  postApiFollowupsByIdDraft,
  postApiFollowupsByIdLookup,
  postApiFollowupsByIdSend,
} from "../client/sdk.gen";
import type { FollowupAnswerBody, FollowupApplyBody, FollowupSendBody } from "../client/types.gen";
import { todosKey } from "../todos";

/** The writes on one follow-up of a todo, each a call that rejects when overlordd refuses it. */

/** `POST /api/followups/:id/accept`: a commitment accepted: an acknowledgement sent at once, the todo in progress. */
export function writeFollowupAccept(project: string, id: number) {
  return postApiFollowupsByIdAccept({
    path: { id: String(id) },
    query: { project },
    throwOnError: true,
  });
}

/** `POST /api/followups/:id/dismiss`: the follow-up set aside, nothing sent or changed. */
export function writeFollowupDismiss(project: string, id: number) {
  return postApiFollowupsByIdDismiss({
    path: { id: String(id) },
    query: { project },
    throwOnError: true,
  });
}

/** `POST /api/followups/:id/draft`: the answer drafted in the owner's voice, `body.comment` the reason it leans on. */
export function writeFollowupDraft(project: string, id: number, body: FollowupAnswerBody) {
  return postApiFollowupsByIdDraft({
    body,
    path: { id: String(id) },
    query: { project },
    throwOnError: true,
  });
}

/** `POST /api/followups/:id/send`: the answer `body.body` sent on the message's channel (or handed back to copy). */
export function writeFollowupSend(project: string, id: number, body: FollowupSendBody) {
  return postApiFollowupsByIdSend({
    body,
    path: { id: String(id) },
    query: { project },
    throwOnError: true,
  });
}

/** `POST /api/followups/:id/lookup`: overlord asked to find the event an update or a delete targets. */
export function writeFollowupLookup(project: string, id: number) {
  return postApiFollowupsByIdLookup({
    path: { id: String(id) },
    query: { project },
    throwOnError: true,
  });
}

/** `POST /api/followups/:id/apply`: the calendar change ordered, the guests notified when `body.notify`. */
export function writeFollowupApply(project: string, id: number, body: FollowupApplyBody) {
  return postApiFollowupsByIdApply({
    body,
    path: { id: String(id) },
    query: { project },
    throwOnError: true,
  });
}

/** Refetches the todos, so a follow-up shows what its action changed without waiting for the next poll. */
export function useRefreshTodos(project: string): () => Promise<void> {
  const queryClient = useQueryClient();
  return () => queryClient.invalidateQueries({ queryKey: todosKey(project) });
}
