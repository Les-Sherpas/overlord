/**
 * The settings page's global search:
 * every section's visible rows ranked by match-sorter, one group per section with matches, a section whose own title
 * holds the query first, then sections by their best match, and the first match of each.
 */

import type { SettingRow, SettingsSection } from "@overlord/api/client/types.gen";
import { matchSorter, rankings } from "match-sorter";
import { filterText } from "./rows";

type SectionName = SettingsSection["id"];

export type SearchResult = {
  /** One group per matching section (its title holding the query, then best match, then page order), best match first. */
  readonly groups: readonly {
    readonly section: SectionName;
    readonly label: string;
    readonly rows: SettingRow[];
  }[];
  readonly counts: ReadonlyMap<SectionName, number>;
  /** The sections with matches, in result order. */
  readonly order: readonly SectionName[];
  readonly firstMatch: ReadonlyMap<SectionName, string>;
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
  sections: readonly SettingsSection[],
  rows: readonly SettingRow[],
  query: string,
): SearchResult {
  // Each section's matches in rank order, the sections in the order of their best match.
  const bySection = new Map<SectionName, SettingRow[]>();
  for (const row of ranked(
    rows.filter((r) => r.visible),
    query,
  )) {
    const matched = bySection.get(row.section);
    if (matched === undefined) {
      bySection.set(row.section, [row]);
    } else {
      matched.push(row);
    }
  }
  const best = [...bySection.keys()];
  const needle = query.trim().toLowerCase();
  const results = sections.flatMap((section, order) => {
    const matched = bySection.get(section.id);
    return matched === undefined
      ? []
      : [
          {
            best: best.indexOf(section.id),
            matched,
            named: section.title.toLowerCase().includes(needle) ? 0 : 1,
            order,
            section,
          },
        ];
  });
  results.sort((a, b) => a.named - b.named || a.best - b.best || a.order - b.order);
  return {
    counts: new Map(results.map((r) => [r.section.id, r.matched.length])),
    firstMatch: new Map(results.map((r) => [r.section.id, r.matched[0]?.id ?? ""])),
    groups: results.map((r) => ({
      label: r.section.title,
      rows: r.matched,
      section: r.section.id,
    })),
    order: results.map((r) => r.section.id),
    total: results.reduce((n, r) => n + r.matched.length, 0),
  };
}
