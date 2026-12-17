/**
 * The settings page's sections: one per section of the payload that holds a visible row, in the payload's order, each
 * with its id in the URL (`/settings?section=merge`), its changed count and, for Security, what in it needs the owner.
 */
import type { SettingRow, Settings } from "@overlord/api/client/types.gen";
import {
  type Group,
  INTEGRATIONS,
  needed,
  ROLES_SECTION,
  type Section,
  sectionGroup,
} from "./rows";
import type { SearchResult } from "./search";
import { sectionsText } from "./sections.i18n";

export type SettingsSection = {
  /** The section's id in the URL. */
  readonly id: string;
  /** What its rows' `section` holds. */
  readonly name: Section;
  readonly title: string;
  readonly lead: string;
  readonly group: Group;
  readonly changed: number;
  readonly alert: string | undefined;
};

/** A section's id in the URL: lowercase, every run of other characters one `-` (`Secrets & backup` → `secrets-backup`). */
export function sectionId(title: string): string {
  return title
    .toLowerCase()
    .replace(/[^a-z]+/gu, "-")
    .replace(/^-|-$/gu, "");
}

/** The sections the page draws content in beyond rows: they are listed even while no row of them is visible. */
const ALWAYS_DRAWN: ReadonlySet<Section> = new Set([ROLES_SECTION, INTEGRATIONS]);

/** Sections that were renamed, split or removed, by their old id in a saved link: where the link lands now. */
const RENAMED: Readonly<Record<string, string>> = {
  backup: "automation",
  capacity: "supervision",
  experimental: "panel",
  janitor: "automation",
  marketplaces: "integrations",
  "mcp-logins": "integrations",
  "mcp-servers": "integrations",
  plugins: "integrations",
  prompts: "roles",
  "role-access": "roles",
  "roles-models": "models",
  schedules: "automation",
  scouts: "integrations",
  secrets: "security",
  skills: "integrations",
  "task-prompts": "roles",
  telemetry: "automation",
  upgrade: "automation",
  vigie: "integrations",
  voice: "roles",
};

/** The section id a link names, with a renamed section's old id read as its new one. */
export function currentSectionId(id: string): string {
  return RENAMED[id] ?? id;
}

/** What the Secrets section says needs the owner: a key that opens nothing, and values a running reader lacks. */
function secretsAlert(group: Group): string | undefined {
  const rows = group.parts.flatMap((p) => p.shown).map(({ row }) => row);
  const key = rows.find((r) => r.key !== undefined)?.key;
  const missing = rows.filter((r) => r.sealed !== undefined && needed(r.sealed)).length;
  const said: string[] = [];
  if (key?.state === "missing") {
    said.push(sectionsText("keyMissing"));
  } else if (key?.state === "empty") {
    said.push(sectionsText("keyEmpty"));
  } else if (key !== undefined && key.state !== "ok") {
    said.push(sectionsText("keyWrong"));
  }
  if (missing > 0) {
    said.push(sectionsText("neededNotSet", { n: missing }));
  }
  return said.length === 0 ? undefined : said.join(" · ");
}

export function settingsSections(data: Settings): SettingsSection[] {
  return data.sections.flatMap(({ id: name, title, lead }) => {
    const group = sectionGroup(name, data.rows);
    if (group.parts.length === 0 && !ALWAYS_DRAWN.has(name)) {
      return [];
    }
    return [
      {
        alert: name === "Security" ? secretsAlert(group) : undefined,
        changed: data.rows.filter((r) => r.visible && r.section === name && r.changed).length,
        group,
        id: sectionId(name),
        lead,
        name,
        title,
      },
    ];
  });
}

/** The visible rows that differ from their default, in section order. */
export function changedRows(data: Settings): SettingRow[] {
  const order = data.sections.map((s) => s.id);
  return data.rows
    .filter((r) => r.visible && r.changed)
    .toSorted((a, b) => order.indexOf(a.section) - order.indexOf(b.section));
}

/** The page's search for a section id (`""` the start) and a query: what a link to the page carries. */
export function pageSearch(
  section: string,
  q: string | undefined,
): { readonly section?: string; readonly q?: string } {
  return {
    ...(section === "" ? {} : { section }),
    ...(q === undefined || q === "" ? {} : { q }),
  };
}

/** Where each tab of the page before the regrouping went: its section's id. */
const TAB_SECTIONS: Readonly<Record<string, string>> = {
  automation: "automation",
  cloud: "security",
  data: "automation",
  experimental: "panel",
  integrations: "integrations",
  merge: "merge",
  panel: "panel",
  prompts: "roles",
  security: "security",
  sessions: "roles",
  tools: "integrations",
};

/** Where an old `/settings?tab=` link lands on the page: Changed only, its tab's section, or the page's start. */
export function legacyTarget(search: {
  readonly tab?: string | undefined;
  readonly q?: string | undefined;
  readonly changed?: 1 | undefined;
}): { readonly section?: string; readonly q?: string } {
  if (search.changed === 1) {
    return pageSearch("changed", search.q);
  }
  return pageSearch(TAB_SECTIONS[search.tab ?? ""] ?? "", search.q);
}

/** The id of the pane that lists every row differing from its default. */
export const CHANGED = "changed";

/** The title and line under it of a pane the page draws itself, in the panel's language; none for any other id. */
export function ownPane(id: string): { readonly title: string; readonly lead: string } | undefined {
  switch (id) {
    case CHANGED:
      return { lead: sectionsText("changedLead"), title: sectionsText("changedTitle") };
    case "appearance":
      return { lead: sectionsText("appearanceLead"), title: sectionsText("appearanceTitle") };
    case "install":
      return { lead: sectionsText("installLead"), title: sectionsText("installTitle") };
    case "reading":
      return { lead: sectionsText("readingLead"), title: sectionsText("readingTitle") };
    case "vault":
      return { lead: sectionsText("vaultLead"), title: sectionsText("vaultTitle") };
    default:
      return undefined;
  }
}

/** The ids of the entries past the payload's sections, drawn by the page itself, in the order the column lists them. */
export const PERSONAL_IDS = ["vault", "appearance", "reading", "install"] as const;

/** The own panes listed with the workspace's sections rather than under Personal: the section id each follows. */
export const OWN_AFTER: Readonly<Record<string, string>> = {
  vault: "security",
};

/** The ids a pane can be opened at: the payload's sections, Changed while it lists something, the personal ones. */
export function paneIds(sections: readonly SettingsSection[], anyChanged: boolean): Set<string> {
  return new Set([...sections.map((s) => s.id), ...(anyChanged ? [CHANGED] : []), ...PERSONAL_IDS]);
}

/** Rows grouped by their section, in the order they come. */
export function bySection(rows: readonly SettingRow[]): [string, SettingRow[]][] {
  const groups = new Map<string, SettingRow[]>();
  for (const row of rows) {
    groups.set(row.section, [...(groups.get(row.section) ?? []), row]);
  }
  return [...groups];
}

/** What the status region says of a search. */
export function matchSentence(total: number, typed: string): string {
  if (total === 0) {
    return sectionsText("noMatch", { typed: typed.trim() });
  }
  return sectionsText("matches", { n: total });
}

/** The heading, the line under it and the alert of the pane shown: a search's results, else the section or own pane. */
export function paneHeading({
  current,
  sections,
  searching,
  typed,
  found,
  said,
}: {
  readonly current: string | null;
  readonly sections: readonly SettingsSection[];
  readonly searching: boolean;
  readonly typed: string;
  readonly found: SearchResult | null;
  readonly said: string;
}): { readonly heading: string; readonly lead: string; readonly alert: string | undefined } {
  if (searching) {
    // No match says so in the pane itself, beside the way out: the lead would only repeat it.
    return {
      alert: undefined,
      heading: sectionsText("resultsFor", { typed: typed.trim() }),
      lead: found?.total === 0 ? "" : said,
    };
  }
  const own = current === null ? undefined : ownPane(current);
  const shown = sections.find((s) => s.id === current);
  return {
    alert: shown?.alert,
    heading: shown?.title ?? own?.title ?? sectionsText("settings"),
    lead: shown?.lead ?? own?.lead ?? "",
  };
}
