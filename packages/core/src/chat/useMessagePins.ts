import {
  messagePinsKey,
  messagePinsQuery,
  pinMessage,
  unpinMessage,
} from "@overlord/api/chat/messagePins";
import type { MessagePin, PinBody } from "@overlord/api/client/types.gen";
import { useIsMutating, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

/** The workspace's pinned messages, newest pinned first; null until the first read has answered. */
export function useMessagePins(project: string): readonly MessagePin[] | null {
  return useQuery(messagePinsQuery(project)).data ?? null;
}

/** Matches the server's descending timestamp and binary-text ID ordering. */
function insertConfirmed(
  pins: readonly MessagePin[] | undefined,
  saved: MessagePin,
): readonly MessagePin[] {
  if (!pins) {
    return [saved];
  }
  if (pins.some((pin) => pin.id === saved.id)) {
    return pins;
  }
  const index = pins.findIndex(
    (pin) =>
      pin.pinned_ts < saved.pinned_ts || (pin.pinned_ts === saved.pinned_ts && pin.id < saved.id),
  );
  return pins.toSpliced(index < 0 ? pins.length : index, 0, saved);
}

/** Only confirmed pins enter the list. Pending pins are tracked across mounts by message identity. */
export function usePinMessage(project: string, session: string, entryKey: string) {
  const queryClient = useQueryClient();
  const key = messagePinsKey(project);
  const mutationKey = [...key, "pin", session, entryKey];
  const pinned = useMessagePins(project)?.find(
    (p) => p.session === session && p.entry_key === entryKey,
  );
  const isPinning = useIsMutating({ mutationKey, exact: true }) > 0;
  const { mutate: pin } = useMutation({
    mutationKey,
    mutationFn: async (body: Omit<PinBody, "session" | "entry_key">) =>
      (await pinMessage(project, { ...body, session, entry_key: entryKey })).data,
    onSuccess: async (saved) => {
      await queryClient.cancelQueries({ queryKey: key });
      queryClient.setQueryData<readonly MessagePin[]>(key, (before) =>
        insertConfirmed(before, saved),
      );
    },
    onSettled: () => void queryClient.invalidateQueries({ queryKey: key }),
  });
  return { isPinning, pin, pinned };
}

/** An unpin disappears at once; a refused request puts the list back as it was. */
export function useUnpinMessage(project: string) {
  const queryClient = useQueryClient();
  const key = messagePinsKey(project);
  const { mutate } = useMutation({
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
    onSettled: () => queryClient.invalidateQueries({ queryKey: key }),
  });
  return mutate;
}
