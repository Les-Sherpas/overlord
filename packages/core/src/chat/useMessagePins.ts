import {
  messagePinsKey,
  messagePinsQuery,
  pinMessage,
  unpinMessage,
} from "@overlord/api/chat/messagePins";
import type { MessagePin, PinBody } from "@overlord/api/client/types.gen";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

/** The workspace's pinned messages, newest pinned first; null until the first read has answered. */
export function useMessagePins(project: string): readonly MessagePin[] | null {
  return useQuery(messagePinsQuery(project)).data ?? null;
}

/**
 * Pins and unpins one workspace's messages. The list shows the change at once and reads again when the request settles;
 * a refused request puts the list back as it was.
 */
export function usePinMessage(project: string) {
  const queryClient = useQueryClient();
  const key = messagePinsKey(project);
  const pins = useMessagePins(project) ?? [];
  const settle = () => queryClient.invalidateQueries({ queryKey: key });
  const pinning = useMutation({
    mutationFn: async (body: PinBody) => (await pinMessage(project, body)).data,
    onError: (_error, _body, before) => queryClient.setQueryData(key, before),
    onMutate: async (body) => {
      await queryClient.cancelQueries({ queryKey: key });
      const before = queryClient.getQueryData<readonly MessagePin[]>(key);
      const optimistic: MessagePin = {
        author: body.author,
        entry_key: body.entry_key,
        id: `pending:${body.session}:${body.entry_key}`,
        lens_id: body.lens_id ?? null,
        pinned_ts: Date.now() / 1000,
        said_ts: body.said_ts ?? null,
        session: body.session,
        text: body.text,
      };
      queryClient.setQueryData<readonly MessagePin[]>(key, [optimistic, ...(before ?? [])]);
      return before;
    },
    onSettled: settle,
  });
  const unpinning = useMutation({
    mutationFn: async (id: string) => (await unpinMessage(project, id)).data,
    onError: (_error, _id, before) => queryClient.setQueryData(key, before),
    onMutate: async (id) => {
      await queryClient.cancelQueries({ queryKey: key });
      const before = queryClient.getQueryData<readonly MessagePin[]>(key);
      queryClient.setQueryData<readonly MessagePin[]>(
        key,
        (before ?? []).filter((p) => p.id !== id),
      );
      return before;
    },
    onSettled: settle,
  });
  return {
    isPinned: (session: string, entryKey: string) => pinOf(pins, session, entryKey) !== undefined,
    pinOf: (session: string, entryKey: string) => pinOf(pins, session, entryKey),
    pin: (body: PinBody) => pinning.mutate(body),
    unpin: (id: string) => unpinning.mutate(id),
  };
}

function pinOf(
  pins: readonly MessagePin[],
  session: string,
  entryKey: string,
): MessagePin | undefined {
  return pins.find((p) => p.session === session && p.entry_key === entryKey);
}
