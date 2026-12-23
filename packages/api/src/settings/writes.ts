import { useMutation, useQueryClient } from "@tanstack/react-query";
import {
  deleteApiSettingsById,
  postApiSettingsByIdRemove,
  putApiSettingsById,
  putApiSettingsByIdModel,
} from "../client/sdk.gen";
import type { SessionModel } from "../client/types.gen";
import { invalidateSettings } from "./query";

/** A write before it runs: a value, or the default given back. */
export type SettingChange =
  | { readonly unset: false; readonly value: string; readonly modelChoice?: SessionModel }
  | { readonly unset: true };

/**
 * One setting's write: the value, or `unset` for the default. Another row's `when` may read this one, so the whole page
 * is read again; `onWritten` runs as the server answers (before that read), `onRefreshed` once it is in.
 */
export function useWriteSetting(
  project: string,
  id: string,
  callbacks: {
    readonly onMutate: () => void;
    readonly onWritten: () => void;
    readonly onRefreshed: () => void;
  },
) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (change: SettingChange) => {
      const target = { path: { id }, query: { project }, throwOnError: true } as const;
      if (change.unset) {
        return (await deleteApiSettingsById(target)).data;
      }
      return change.modelChoice === undefined
        ? (await putApiSettingsById({ ...target, body: { value: change.value } })).data
        : (await putApiSettingsByIdModel({ ...target, body: change.modelChoice })).data;
    },
    onMutate: callbacks.onMutate,
    onSuccess: async () => {
      callbacks.onWritten();
      await invalidateSettings(queryClient, project);
      callbacks.onRefreshed();
    },
  });
}

/** A listed scout's Remove: the server runs the row's `remove` (retiring it first when it runs), then the row is gone. */
export function useRemoveSetting(project: string, id: string, onRemoved: () => void) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () =>
      (await postApiSettingsByIdRemove({ path: { id }, query: { project }, throwOnError: true }))
        .data,
    onSuccess: async () => {
      onRemoved();
      await invalidateSettings(queryClient, project);
    },
  });
}
