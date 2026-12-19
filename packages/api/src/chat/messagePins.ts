import { queryOptions } from "@tanstack/react-query";
import {
  getApiMessagePins,
  postApiMessagePins,
  postApiMessagePinsByIdUnpin,
} from "../client/sdk.gen";
import type { PinBody } from "../client/types.gen";

/** The root of the workspace's message pins query: the change stream's `message-pins` topic invalidates it. */
export function messagePinsKey(project: string) {
  return ["message-pins", project] as const;
}

/** `GET /api/message-pins`: the workspace's pinned messages, newest pinned first. */
export function messagePinsQuery(project: string) {
  return queryOptions({
    queryFn: async () => (await getApiMessagePins({ query: { project }, throwOnError: true })).data,
    queryKey: messagePinsKey(project),
  });
}

/** `POST /api/message-pins`: pins the message; one already pinned answers its existing pin. */
export function pinMessage(project: string, body: PinBody) {
  return postApiMessagePins({ body, query: { project }, throwOnError: true });
}

/** `POST /api/message-pins/:id/unpin`: removes the pin; `removed` is false when it was already gone. */
export function unpinMessage(project: string, id: string) {
  return postApiMessagePinsByIdUnpin({ path: { id }, query: { project }, throwOnError: true });
}
