import { useQuery } from "@tanstack/react-query";
import { getApiSourcesIconsQueryKey } from "./client/@tanstack/react-query.gen";
import { getApiSourcesIcons } from "./client/sdk.gen";
import { sdkQuery } from "./query";

/** The workspace's uploaded icons, by channel. */
export const sourceIconsQuery = sdkQuery(getApiSourcesIcons, getApiSourcesIconsQueryKey);

/**
 * The workspace's uploaded icons, channel → URL; empty outside a workspace, while loading or when the read fails, so a
 * mark draws its logo at once and never waits on the network.
 */
export function useSourceIcons(project: string | null): ReadonlyMap<string, string> {
  const { data } = useQuery({
    ...sourceIconsQuery({ query: { project: project ?? "" } }),
    enabled: project !== null,
    select: (d) => new Map(d.icons.map((i) => [i.source, i.url])),
    staleTime: 60_000,
  });
  return data ?? EMPTY;
}

const EMPTY: ReadonlyMap<string, string> = new Map();
