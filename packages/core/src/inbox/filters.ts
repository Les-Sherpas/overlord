import type { TodoCounts } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { sourceLabel } from "../sources";
import { stateWord } from "../vocab";
import { BAND_LABELS, BANDS } from "./bands";

/** The levels, most pressing first. */
export const LEVELS = ["CRITICAL", "HIGH", "MEDIUM", "LOW", "NONE"] as const;

/** The states a todo moves through: the actionable ones first, then the ones with nothing left to do. */
const STATES = [
  "new",
  "ask",
  "error",
  "in_progress",
  "delegating",
  "postponed",
  "stale",
  "noise",
  "done",
  "cancelled",
] as const;

/** The Age filter's steps, from the message's time: disjoint, youngest first. */
const AGES = ["today", "week", "month", "older"] as const;

const AGE_LABELS: Readonly<Record<string, string>> = {
  month: "7–30 days",
  older: "Older than 30 days",
  today: "Today",
  week: "1–7 days",
};

/** The Committed filter's values: asked of the user (they accepted it), made by them (they said they would), or neither. */
const COMMITMENT_LABELS: Readonly<Record<string, string>> = {
  asked: "Asked of me",
  made: "Made by me",
  no: "Not committed",
};

/** The scouts in Settings → Integrations' order; a source no scout has (typed by you) after them. */
const SOURCE_ORDER = ["slack", "gmail-work", "gmail-perso", "whatsapp", "imessage"];

/** One filter of the bar: the view's column it sets, its name, its values in order with their names. */
export type FilterDim = {
  readonly id: string;
  readonly label: string;
  readonly values: readonly string[];
  readonly name: (value: string) => string;
};

/** The values a filter offers: its own in order, zero or not, then any the counts hold beyond them, most first. */
function ordered(order: readonly string[], tally: Readonly<Record<string, number>> = {}): string[] {
  const extra = Object.entries(tally)
    .filter(([value, n]) => !order.includes(value) && n > 0)
    .toSorted(([, a], [, b]) => b - a)
    .map(([value]) => value);
  return [...order, ...extra];
}

/** The bar's filters, in the order the user reads them: what needs them, how pressing, where it stands, how old, from where. */
export function inboxDims(vocab: Vocab, counts: TodoCounts | undefined): readonly FilterDim[] {
  return [
    {
      id: "band",
      label: "Attention",
      name: (v) => BAND_LABELS[v as keyof typeof BAND_LABELS] ?? v,
      values: BANDS,
    },
    {
      id: "level",
      label: "Priority",
      name: (v) => (v === "NONE" ? "None" : v.charAt(0) + v.slice(1).toLowerCase()),
      values: LEVELS,
    },
    {
      id: "state",
      label: "State",
      name: (v) => stateWord(vocab, "todo", v),
      values: ordered(STATES, counts?.state),
    },
    { id: "age", label: "Age", name: (v) => AGE_LABELS[v] ?? v, values: AGES },
    {
      id: "commitment",
      label: "Committed",
      name: (v) => COMMITMENT_LABELS[v] ?? v,
      values: ["asked", "made", "no"],
    },
    {
      id: "source",
      label: "Source",
      name: sourceLabel,
      // Every source the server counts (each scout Settings lists, at 0 too), in Settings' order.
      values: ordered(
        SOURCE_ORDER.filter((s) => counts === undefined || s in counts.source),
        counts?.source,
      ),
    },
  ];
}

/** What a filter's button says it holds: "All", one or two value names, or the first two and how many more. */
export function dimSummary(dim: FilterDim, chosen: readonly string[]): string {
  if (chosen.length === 0) {
    return "All";
  }
  const names = dim.values.filter((v) => chosen.includes(v)).map(dim.name);
  const rest = chosen.filter((v) => !dim.values.includes(v)).map(dim.name);
  const all = [...names, ...rest];
  return all.length > 2 ? `${all.slice(0, 2).join(", ")} +${all.length - 2}` : all.join(", ");
}

/** How many todos each filter's values hold under every other filter, by the filter's id. */
export function filterTallies(
  counts: TodoCounts | undefined,
): Readonly<Record<string, Readonly<Record<string, number>> | undefined>> {
  return {
    age: counts?.age,
    band: counts?.band,
    commitment: counts?.commitment,
    level: counts?.level,
    source: counts?.source,
    state: counts?.state,
  };
}

/**
 * What a filter's button says it holds: `dimSummary` for none or one value ("All", "Needs you"), else the first value in
 * the filter's order and how many more ("Needs you +2"), so a menu with several values chosen still names one.
 */
export function chipSummary(dim: FilterDim, chosen: readonly string[]): string {
  if (chosen.length < 2) {
    return dimSummary(dim, chosen);
  }
  const [first] = dim.values.filter((v) => chosen.includes(v));
  return `${dim.name(first ?? chosen[0] ?? "")} +${chosen.length - 1}`;
}

/** Whether `chosen` holds the same values as `base`, in any order: a filter on its default does not narrow the view. */
export function sameValues(
  chosen: readonly string[],
  base: readonly string[] | undefined,
): boolean {
  const want = base ?? [];
  return chosen.length === want.length && chosen.every((v) => want.includes(v));
}
