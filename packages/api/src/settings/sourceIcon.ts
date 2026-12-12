import { useMutation, useQueryClient } from "@tanstack/react-query";
import { getApiSourcesIconsQueryKey } from "../client/@tanstack/react-query.gen";
import { deleteApiSourcesBySourceIcon, putApiSourcesBySourceIcon } from "../client/sdk.gen";
import type { SourceIcon } from "../client/types.gen";

/**
 * A scout source's uploaded icon: `upload` sends the picture `encode` makes of a pick (base64 of a PNG), `reset` brings
 * the logo back. Every mark of the source reads again once one lands; `onChanged` / `onReset` run first.
 */
export function useSourceIconWrites<TPick>({
  source,
  project,
  encode,
  onFailed,
  onChanged,
  onReset,
}: {
  readonly source: SourceIcon["source"];
  readonly project: string;
  readonly encode: (picked: TPick) => Promise<string>;
  readonly onFailed: (error: unknown) => void;
  readonly onChanged: () => void;
  readonly onReset: () => void;
}) {
  const queryClient = useQueryClient();
  const target = { path: { source }, query: { project }, throwOnError: true } as const;
  const refresh = () =>
    queryClient.invalidateQueries({ queryKey: getApiSourcesIconsQueryKey({ query: { project } }) });
  const upload = useMutation({
    mutationFn: async (picked: TPick) => {
      const data = await encode(picked);
      return (await putApiSourcesBySourceIcon({ ...target, body: { data, mimeType: "image/png" } }))
        .data;
    },
    onError: onFailed,
    onSuccess: async () => {
      onChanged();
      await refresh();
    },
  });
  const reset = useMutation({
    mutationFn: async () => (await deleteApiSourcesBySourceIcon(target)).data,
    onError: onFailed,
    onSuccess: async () => {
      onReset();
      await refresh();
    },
  });
  return { reset, upload };
}
