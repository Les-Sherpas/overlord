import { useMutation, useQueryClient } from "@tanstack/react-query";
import {
  deleteApiSettingsById,
  postApiSettingsByIdRemove,
  putApiSettingsById,
} from "../client/sdk.gen";
import { snapshotQuery } from "../snapshot";
import { invalidateSettings } from "./query";

/** The panel's language: the snapshot carries it, so its write reads the snapshot again and the panel switches at once. */
const PANEL_LANGUAGE = "panel.language";

/** A write before it runs: a value, or the default given back. */
export type SettingChange =
  | { readonly unset: false; readonly value: string }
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
      const { data } = change.unset
        ? await deleteApiSettingsById(target)
        : await putApiSettingsById({ ...target, body: { value: change.value } });
      return data;
    },
    onMutate: callbacks.onMutate,
    onSuccess: async () => {
      callbacks.onWritten();
      await Promise.all([
        invalidateSettings(queryClient, project),
        id === PANEL_LANGUAGE
          ? queryClient.invalidateQueries({ queryKey: snapshotQuery(project).queryKey })
          : null,
      ]);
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
