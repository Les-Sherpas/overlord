import { chantiersQuery } from "@overlord/api/chantiers/query";
import { lensesQuery } from "@overlord/api/lenses/query";
import { pluginsQuery } from "@overlord/api/plugins/query";
import { snapshotQuery } from "@overlord/api/snapshot";
import { useQuery } from "@tanstack/react-query";
import { useNow } from "../now";
import { screenRegistry } from "../plugins/registry";
import { type DashboardCard, dashboardCards } from "./cards";
import type { DashboardItem } from "./items";

/** The dashboard's cards now, from the snapshot, the agents' lenses and the plugins overlordd loaded; empty until the snapshot is read. */
export function useDashboardCards(project: string): readonly DashboardCard[] {
  const snapshot = useQuery(snapshotQuery(project));
  const plugins = useQuery(pluginsQuery(project));
  const chantiers = useQuery(chantiersQuery(project));
  const lenses = useQuery(lensesQuery(project, { placement: "dashboard" }));
  const now = useNow();
  if (snapshot.data === undefined) {
    return [];
  }
  return dashboardCards(snapshot.data, now, {
    chantiers: chantiers.data,
    lenses: lenses.data?.lenses ?? [],
    plugins: screenRegistry(plugins.data, []).cards,
  });
}

/** The dashboard's cards as `%` items. */
export function useCardItems(project: string): readonly DashboardItem[] {
  return useDashboardCards(project).map((card) => card.item);
}
