import { queryOptions, useMutation, useQueryClient } from "@tanstack/react-query";
import { getApiBrowserQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiBrowser, postApiBrowserTabsByIdClose } from "../client/sdk.gen";
import type { BrowserState, BrowserTab } from "../client/types.gen";
import { sdkQuery } from "../query";

export type { BrowserState, BrowserTab };

/** How often the Browser page reads the server browser's tabs again: tabs open and close with no change-stream topic. */
export const BROWSER_REFRESH_MS = 2000;

/** `GET /api/browser`: whether there is a server browser, whether its host answers, and its tabs across every workspace. */
export const browserQuery = queryOptions({
  ...sdkQuery(getApiBrowser, getApiBrowserQueryKey)(),
  // Without a configured browser there is nothing to wait for.
  refetchInterval: (query) => (query.state.data?.enabled === false ? false : BROWSER_REFRESH_MS),
});

/**
 * Closes tab `id` whoever drives it (`POST /api/browser/tabs/{id}/close`), then reads the tabs again. Its driving
 * session's next call on the tab fails saying the user closed it.
 */
export function useCloseBrowserTab() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => {
      const out = await postApiBrowserTabsByIdClose({ path: { id }, throwOnError: true });
      return out.data;
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: browserQuery.queryKey }),
  });
}

/** The path of tab `id`'s live WebSocket, under the API's base. */
export function browserLiveSocketPath(id: string): string {
  return `/api/browser/tabs/${encodeURIComponent(id)}/live`;
}
