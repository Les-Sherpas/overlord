/**
 * The settings page's sections: one per section of the payload that holds a visible row, in tab order, each with its
 * id in the URL (`/settings?section=merge`), its changed count and, for Secrets, what in it needs the owner.
 */
import type { SettingRow, Settings, SettingsTab } from "@overlord/api/client/types.gen";
import { type Group, needed, tabGroups } from "./rows";
import type { SearchResult } from "./search";

export type SettingsSection = {
  readonly id: string;
  readonly title: string;
  readonly tab: SettingsTab;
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

/** The id of the section of the one-shot prompts no session reads. */
export const TASK_PROMPTS = "task-prompts";

/**
 * The line under a section's heading where its tab's lead would not say what it holds: the sections that share the
 * Sessions tab with Roles but hold prompts no role reads.
 */
const SECTION_LEADS: Readonly<Record<string, string>> = {
  [TASK_PROMPTS]:
    "The one-shot prompts no session reads, Overlord's and Vigie's. The next use runs your text; what a role's sessions read is under Roles.",
  voice:
    "How you write. Every session reads it before it speaks in your name, and Vigie drafts replies in it.",
};

/** Sections that were renamed, split or removed, by their old id in a saved link: where the link lands now. */
const RENAMED: Readonly<Record<string, string>> = {
  prompts: TASK_PROMPTS,
  "role-access": "roles",
  "roles-models": "models",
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
    said.push("key missing: no secret can be read");
  } else if (key?.state === "empty") {
    said.push("key file holds no key: no secret can be read");
  } else if (key !== undefined && key.state !== "ok") {
    said.push("wrong key: no secret can be read");
  }
  if (missing > 0) {
    said.push(`${missing} needed, not set`);
  }
  return said.length === 0 ? undefined : said.join(" · ");
}

export function settingsSections(data: Settings): SettingsSection[] {
  return data.tabs.flatMap((tab) =>
    tabGroups(tab, data.rows).map((group) => ({
      alert: group.section === "Secrets" ? secretsAlert(group) : undefined,
      changed: data.rows.filter((r) => r.visible && r.section === group.section && r.changed)
        .length,
      group,
      id: sectionId(group.section),
      tab,
      title: group.section,
    })),
  );
}

/** The visible rows that differ from their default, in section order. */
export function changedRows(data: Settings): SettingRow[] {
  const order = data.tabs.flatMap((t) => t.groups);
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

/** Where an old `/settings?tab=` link lands on the page: Changed only, its tab's first section, or the page's start. */
export function legacyTarget(
  search: {
    readonly tab?: string | undefined;
    readonly q?: string | undefined;
    readonly changed?: 1 | undefined;
  },
  sections: readonly SettingsSection[],
): { readonly section?: string; readonly q?: string } {
  if (search.changed === 1) {
    return pageSearch("changed", search.q);
  }
  // The Prompts tab is gone: its prompts are Task prompts and Voice, beside Roles.
  if (search.tab === "prompts") {
    return pageSearch(TASK_PROMPTS, search.q);
  }
  const tab = search.tab === "cloud" ? "security" : search.tab;
  const first = sections.find((s) => s.tab.id === tab);
  return pageSearch(first?.id ?? "", search.q);
}

/** The id of the pane that lists every row differing from its default. */
export const CHANGED = "changed";

/** The title and line under it of every pane the page draws itself. */
export const OWN_PANES: Readonly<
  Record<string, { readonly title: string; readonly lead: string }>
> = {
  [CHANGED]: {
    lead: "Every setting that differs from its default. Reset one to give it back its default.",
    title: "Changed",
  },
  appearance: { lead: "How this browser draws overlord.", title: "Appearance" },
  install: { lead: "Overlord as an app on this device.", title: "Install app" },
  reading: {
    lead: "How this browser sets the chat's text and what its message box proposes.",
    title: "Reading",
  },
  passkeys: {
    lead: "The passkeys that sign in here: add one for your phone or another computer.",
    title: "Passkeys",
  },
  vault: {
    lead: "The password-manager grants open on your nodes, and the nodes that can open one.",
    title: "Vault",
  },
};

/** The ids of the entries past the payload's sections, drawn by the page itself, in the order the column lists them. */
export const PERSONAL_IDS = ["passkeys", "vault", "appearance", "reading", "install"] as const;

/** The own panes listed under a tab rather than under Personal: the tab label each one sits in. */
export const OWN_TAB: Readonly<Record<string, string>> = {
  passkeys: "Security",
  vault: "Security",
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
    return `No setting matches “${typed.trim()}”.`;
  }
  return total === 1 ? "1 setting matches." : `${total} settings match.`;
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
      heading: `Results for “${typed.trim()}”`,
      lead: found?.total === 0 ? "" : said,
    };
  }
  const own = current === null ? undefined : OWN_PANES[current];
  const shown = sections.find((s) => s.id === current);
  return {
    alert: shown?.alert,
    heading: shown?.title ?? own?.title ?? "Settings",
    lead:
      (shown === undefined ? undefined : SECTION_LEADS[shown.id]) ??
      shown?.tab.lead ??
      own?.lead ??
      "",
  };
}
