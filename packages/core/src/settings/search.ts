/**
 * The settings page's global search:
 * every tab's visible rows ranked by match-sorter, one group per tab with matches, a tab whose own label holds the
 * query first, then tabs by their best match, and the first match of each.
 */

import type { SettingRow, SettingsTab } from "@overlord/api/client/types.gen";
import { matchSorter, rankings } from "match-sorter";
import { filterText } from "./rows";

type TabId = SettingsTab["id"];

export type SearchResult = {
  /** One group per matching tab (its label holding the query, then best match, then tab order), best match first. */
  readonly groups: readonly {
    readonly tab: TabId;
    readonly label: string;
    readonly rows: SettingRow[];
  }[];
  readonly counts: ReadonlyMap<TabId, number>;
  /** The tabs with matches, in result order. */
  readonly order: readonly TabId[];
  readonly firstMatch: ReadonlyMap<TabId, string>;
  readonly total: number;
};

/**
 * The rows holding every word of `query`, best first, ordered by how well they hold its first word (match-sorter's way
 * with several words). A word counts at a word's start, inside a word, or as the initials of the row's words (`og` for
 * OpenCode Go), never as letters strewn across unrelated words.
 */
function ranked(rows: readonly SettingRow[], query: string): readonly SettingRow[] {
  return query
    .split(/\s+/u)
    .filter((word) => word !== "")
    .reduceRight<readonly SettingRow[]>(
      (left, word) => matchSorter(left, word, { keys: [filterText], threshold: rankings.ACRONYM }),
      rows,
    );
}

/** The matches for `query` among `rows`; a row its condition hides never matches. */
export function searchSettings(
  tabs: readonly SettingsTab[],
  rows: readonly SettingRow[],
  query: string,
): SearchResult {
  // Each tab's matches in rank order, the tabs in the order of their best match.
  const byTab = new Map<TabId, SettingRow[]>();
  for (const row of ranked(
    rows.filter((r) => r.visible),
    query,
  )) {
    const matched = byTab.get(row.tab);
    if (matched === undefined) {
      byTab.set(row.tab, [row]);
    } else {
      matched.push(row);
    }
  }
  const best = [...byTab.keys()];
  const needle = query.trim().toLowerCase();
  const results = tabs.flatMap((tab, order) => {
    const matched = byTab.get(tab.id);
    return matched === undefined
      ? []
      : [
          {
            best: best.indexOf(tab.id),
            matched,
            named: tab.label.toLowerCase().includes(needle) ? 0 : 1,
            order,
            tab,
          },
        ];
  });
  results.sort((a, b) => a.named - b.named || a.best - b.best || a.order - b.order);
  return {
    counts: new Map(results.map((r) => [r.tab.id, r.matched.length])),
    firstMatch: new Map(results.map((r) => [r.tab.id, r.matched[0]?.id ?? ""])),
    groups: results.map((r) => ({ label: r.tab.label, rows: r.matched, tab: r.tab.id })),
    order: results.map((r) => r.tab.id),
    total: results.reduce((n, r) => n + r.matched.length, 0),
  };
}
