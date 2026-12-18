/**
 * The dashboard's cards as data: the default ones (tasks, the week, the merge queue), each only while it has something
 * to say, then the lenses agents set (`lens_set`), then the plugin screens that opted in as cards. The page
 * draws them; `%` and Cite read their facts.
 */
import type { Chantier, ChantiersView, Snapshot } from "@overlord/api/client/types.gen";
import type { Lens } from "@overlord/api/lenses/query";
import type { Vocab } from "@overlord/api/vocab";
import { weekly } from "../chantiers/weekly";
import type { ScreenEntry } from "../plugins/registry";
import { word } from "../vocab";
import type { DashboardItem } from "./items";
import { rowsOfSize, type Size } from "./layout";
import {
  type Day,
  inQueue,
  lastSevenDays,
  type MergeMix,
  mergeMix,
  openCount,
  type TaskMix,
  taskMix,
} from "./metrics";

export type DashboardCard =
  | {
      readonly kind: "chantiers";
      readonly item: DashboardItem;
      readonly chantiers: readonly Chantier[];
      readonly titles: readonly string[];
      readonly defaultSection: string;
      readonly error: string | null;
    }
  | { readonly kind: "tasks"; readonly item: DashboardItem; readonly mix: TaskMix }
  | { readonly kind: "week"; readonly item: DashboardItem; readonly days: readonly Day[] }
  | {
      readonly kind: "weekly";
      readonly item: DashboardItem;
      readonly chantiers: ChantiersView;
      readonly now: number;
    }
  | { readonly kind: "merge"; readonly item: DashboardItem; readonly mix: MergeMix }
  | { readonly kind: "lens"; readonly item: DashboardItem; readonly lens: Lens }
  | { readonly kind: "plugin"; readonly item: DashboardItem; readonly screen: ScreenEntry };

/** What a card is before the user sizes it: both columns wide, so a narrow dock never squeezes it; a plugin card's declared `size` sets its rows. */
export function defaultSize(card: DashboardCard): Size {
  if (card.kind === "chantiers") {
    // A list the owner reads and types into: both columns, four rows, scrolling inside past that.
    return { h: 4, w: 2 };
  }
  if (card.kind === "weekly") {
    return { h: 3, w: 2 };
  }
  return { h: card.kind === "plugin" ? rowsOfSize(card.screen.card?.size) : 2, w: 2 };
}

function counted(parts: readonly [number, string][]): string[] {
  return parts.filter(([n]) => n > 0).map(([n, what]) => `${n} ${what}`);
}

/** What a lens's refresh script is up to, when the user should know: waiting for review, refused, or failing. Null while all is well. */
export function lensStatus(lens: Lens): string | null {
  const script = lens.script;
  if (script === null) {
    return null;
  }
  if (script.review === "pending") {
    return "Its refresh script waits for a reviewer.";
  }
  if (script.review === "rejected") {
    return script.reasons === null
      ? "Its refresh script was rejected."
      : `Its refresh script was rejected: ${script.reasons}`;
  }
  return script.error === null ? null : `Its last refresh failed: ${script.error}`;
}

/** What the dashboard draws besides the snapshot: the plugin cards, the chantiers file and the dashboard lenses. */
export type CardSources = {
  readonly plugins: readonly ScreenEntry[];
  readonly chantiers: ChantiersView | undefined;
  readonly lenses: readonly Lens[];
};

/** The cards to draw now, in order; empty when there is nothing to say and no plugin card. */
export function dashboardCards(
  snapshot: Snapshot,
  now: number,
  { plugins, chantiers, lenses }: CardSources,
): DashboardCard[] {
  const vocab: Vocab = snapshot.vocab;
  const tasks = word(vocab, "ticket", { many: true, sentence: true });
  const cards: DashboardCard[] = [];
  if (chantiers?.configured === true) {
    cards.push({
      chantiers: chantiers.chantiers,
      defaultSection: chantiers.default_section,
      error: chantiers.error ?? null,
      item: {
        facts:
          chantiers.error === undefined
            ? chantiers.chantiers.map((c) => `${c.title}: ${c.steps.length} to do`)
            : [`the chantiers file cannot be read: ${chantiers.error}`],
        kind: "card",
        ref: "chantiers",
        title: "Chantiers",
      },
      kind: "chantiers",
      titles: chantiers.titles,
    });
  }
  const mix = taskMix(snapshot);
  const open = openCount(mix);
  if (open > 0) {
    cards.push({
      item: {
        facts: [
          `${open} open`,
          ...counted([
            [mix.down, "down"],
            [mix.stuck, "stuck"],
            [mix.asking, "asking you"],
            [mix.working, "working"],
            [mix.waiting, "waiting"],
          ]),
          ...mix.trouble.map((t) => `${t.down ? "down" : "stuck"}: ${t.title} (${t.slug})`),
        ],
        kind: "card",
        ref: "tasks",
        title: tasks,
      },
      kind: "tasks",
      mix,
    });
  }
  const days = lastSevenDays(snapshot, now);
  const closed = days.reduce((n, d) => n + d.closed, 0);
  const opened = days.reduce((n, d) => n + d.opened, 0);
  if (closed + opened > 0) {
    cards.push({
      days,
      item: {
        facts: [`${closed} done and ${opened} opened in the last 7 days`],
        kind: "card",
        ref: "week",
        title: "This week",
      },
      kind: "week",
    });
  }
  if (chantiers?.configured === true && chantiers.error === undefined) {
    const report = weekly(chantiers, now, 0);
    cards.push({
      chantiers,
      item: {
        facts: [
          ...report.doing.map((c) => `in progress, ${c.title}: ${c.steps.join("; ")}`),
          ...report.done.map((c) => `done this week, ${c.title}: ${c.steps.join("; ")}`),
        ],
        kind: "card",
        ref: "weekly",
        title: "Weekly",
      },
      kind: "weekly",
      now,
    });
  }
  const merge = mergeMix(snapshot);
  if (inQueue(merge) + merge.merged > 0 || (merge.reviews ?? 0) > 0) {
    cards.push({
      item: {
        facts: counted([
          [merge.preparing, "preparing"],
          [merge.ready, "ready"],
          [merge.merging, "merging"],
          [merge.merged, "merged"],
          [merge.reviews ?? 0, "reviews waiting for a reviewer"],
        ]),
        kind: "card",
        ref: "merge",
        title: "Merge queue",
      },
      kind: "merge",
      mix: merge,
    });
  }
  for (const lens of lenses) {
    const status = lensStatus(lens);
    cards.push({
      item: {
        facts: [`a lens set by ${lens.set_by}`, ...(status === null ? [] : [status])],
        kind: "card",
        ref: `lens:${lens.id}`,
        title: lens.title,
      },
      kind: "lens",
      lens,
    });
  }
  for (const screen of plugins) {
    cards.push({
      item: {
        facts: [`a card of the plugin ${screen.pluginId}`],
        kind: "card",
        ref: `${screen.pluginId}/${screen.screenId}`,
        title: screen.title,
      },
      kind: "plugin",
      screen,
    });
  }
  return cards;
}
