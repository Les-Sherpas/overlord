/**
 * The items the user can cite with `%` (in the composer) or a Cite button: the questions and approvals waiting on them,
 * the dashboard's cards. Each has a short handle, its `%` ref (`Q12`, `A4`, `tasks`, `release-radar/next`), drawn as its
 * chip and written in the citation's marker, so the session reads which item the user means and the facts they saw.
 */
import type { Citation } from "../chat/cite";

/** What an item is, as the citation's marker and the `%` list's groups name it. */
export type ItemKind = "question" | "approval" | "card";

export type DashboardItem = {
  readonly kind: ItemKind;
  /** The handle after `%`: no whitespace, unique among the items listed at once. */
  readonly ref: string;
  /** One line naming it: the question's text, the approval's subject, the card's title. */
  readonly title: string;
  /** Its facts as the user sees them now, one per line (who asks and since when, the card's numbers). */
  readonly facts: readonly string[];
  /** Its facts as the citation quotes them to the session, in English whatever the panel shows; `facts` when absent. */
  readonly quoted?: readonly string[];
};

/** The key an item's citation is queued under in the composer: citing it again replaces it, never doubles it. */
export function itemQueueKey(item: Pick<DashboardItem, "ref">): string {
  return `item:${item.ref}`;
}

/** `item` as a citation: its handle and kind in the marker, its title then its facts quoted. */
export function itemCitation(item: DashboardItem): Citation {
  return {
    excerpt: [item.title, ...(item.quoted ?? item.facts)].join("\n"),
    source: { kind: "item", ref: item.ref, what: item.kind },
  };
}

/** The items for the `%` word typed so far (`query`, without the `%`): handle prefix first, then words of the title. */
export function matchItems(items: readonly DashboardItem[], query: string): DashboardItem[] {
  const q = query.trim().toLowerCase();
  if (q === "") {
    return [...items];
  }
  const rank = (item: DashboardItem): number => {
    const ref = item.ref.toLowerCase();
    if (ref === q) {
      return 0;
    }
    if (ref.startsWith(q)) {
      return 1;
    }
    const words = item.title.toLowerCase().split(/[^\p{L}\p{N}]+/u);
    return q.split(/\s+/u).every((part) => words.some((w) => w.startsWith(part))) ? 2 : 3;
  };
  return items
    .map((item) => ({ item, rank: rank(item) }))
    .filter((r) => r.rank < 3)
    .sort((a, b) => a.rank - b.rank)
    .map((r) => r.item);
}
