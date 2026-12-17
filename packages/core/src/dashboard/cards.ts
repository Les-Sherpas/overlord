/**
 * The dashboard's cards as data: the default ones (tasks, the week, the merge queue), each only while it has something
 * to say, then the plugin screens that opted in as cards. The page draws them; `%` and Cite read their facts.
 */
import type { Chantier, ChantiersView, Snapshot } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { weekly } from "../chantiers/weekly";
import type { ScreenEntry } from "../plugins/registry";
import { word } from "../vocab";
import { cardsText } from "./cards.i18n";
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

type CountKey = Parameters<typeof cardsText>[0];

function counted(
  parts: readonly [number, CountKey][],
  params: Record<string, string> = {},
): string[] {
  return parts.filter(([n]) => n > 0).map(([n, key]) => cardsText(key, { ...params, n }));
}

/** The cards to draw now, in order; empty when there is nothing to say and no plugin card. */
export function dashboardCards(
  snapshot: Snapshot,
  plugins: readonly ScreenEntry[],
  now: number,
  chantiers: ChantiersView | undefined,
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
            ? chantiers.chantiers.map((c) =>
                cardsText("chantierSteps", { n: c.steps.length, title: c.title }),
              )
            : [cardsText("unreadable", { error: chantiers.error })],
        kind: "card",
        ref: "chantiers",
        title: cardsText("chantiers"),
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
          cardsText("open", { n: open }),
          ...counted([
            [mix.down, "down"],
            [mix.stuck, "stuck"],
            [mix.asking, "asking"],
            [mix.working, "working"],
            [mix.waiting, "waiting"],
          ]),
          ...mix.trouble.map((t) =>
            cardsText("trouble", {
              slug: t.slug,
              state: cardsText(t.down ? "troubleDown" : "troubleStuck"),
              title: t.title,
            }),
          ),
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
        facts: [cardsText("week", { closed, opened })],
        kind: "card",
        ref: "week",
        title: cardsText("thisWeek"),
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
          ...report.doing.map((c) =>
            cardsText("doing", { steps: c.steps.join(cardsText("stepSeparator")), title: c.title }),
          ),
          ...report.done.map((c) =>
            cardsText("done", { steps: c.steps.join(cardsText("stepSeparator")), title: c.title }),
          ),
        ],
        kind: "card",
        ref: "weekly",
        title: cardsText("weekly"),
      },
      kind: "weekly",
      now,
    });
  }
  const merge = mergeMix(snapshot);
  if (inQueue(merge) + merge.merged > 0 || (merge.reviews ?? 0) > 0) {
    cards.push({
      item: {
        facts: counted(
          [
            [merge.preparing, "preparing"],
            [merge.ready, "ready"],
            [merge.merging, "merging"],
            [merge.merged, "merged"],
            [merge.reviews ?? 0, "reviews"],
          ],
          { reviewer: word(vocab, "reviewer") },
        ),
        kind: "card",
        ref: "merge",
        title: cardsText("mergeQueue"),
      },
      kind: "merge",
      mix: merge,
    });
  }
  for (const screen of plugins) {
    cards.push({
      item: {
        facts: [cardsText("plugin", { plugin: screen.pluginId })],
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
