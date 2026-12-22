import { chantiersQuery } from "@overlord/api/chantiers/query";
import { type Lens, lensesQuery } from "@overlord/api/lenses/query";
import { pluginsQuery } from "@overlord/api/plugins/query";
import { snapshotQuery } from "@overlord/api/snapshot";
import { useQuery } from "@tanstack/react-query";
import { useNow } from "../now";
import { screenRegistry } from "../plugins/registry";
import { type DashboardCard, dashboardCards } from "./cards";
import type { DashboardItem } from "./items";

/** The cards now and the last successful dashboard lens inventory, undefined until one has been read. */
export function useDashboardCards(project: string): {
  readonly cards: readonly DashboardCard[];
  readonly dashboardLenses: readonly Lens[] | undefined;
} {
  const snapshot = useQuery(snapshotQuery(project));
  const plugins = useQuery(pluginsQuery(project));
  const chantiers = useQuery(chantiersQuery(project));
  const lenses = useQuery(lensesQuery(project, { placement: "dashboard" }));
  const now = useNow();
  const dashboardLenses = lenses.data?.lenses;
  const cards =
    snapshot.data === undefined
      ? []
      : dashboardCards(snapshot.data, now, {
          chantiers: chantiers.data,
          lenses: dashboardLenses ?? [],
          plugins: screenRegistry(plugins.data, []).cards,
        });
  return { cards, dashboardLenses };
}

/** The dashboard's cards as `%` items. */
export function useCardItems(project: string): readonly DashboardItem[] {
  return useDashboardCards(project).cards.map((card) => card.item);
}
