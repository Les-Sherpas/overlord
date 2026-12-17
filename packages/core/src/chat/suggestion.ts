import type { DashboardItem, ItemKind } from "../dashboard/items";
import { matchItems } from "../dashboard/items";
import { chatText } from "./chat.i18n";
import type { Chip } from "./chips";

/** One completion offered above the composer: what it shows, and the word it puts in place of the typed one. */
export type Suggestion = {
  readonly key: string;
  readonly label: string;
  readonly detail?: string;
  /** Replaces the word under the caret, from the `/` or the `@`, when it makes no chip. */
  readonly insert: string;
  /** Enter sends it at once: a command that takes no input. */
  readonly runs?: boolean;
  /** The chip the typed word becomes (`chips.ts`): a skill, a command, a file, a ticket. */
  readonly chip?: Chip;
  /** The `%` list's heading this row sits under; rows of one group are adjacent. */
  readonly group?: string;
  /** The dashboard item choosing it cites: the typed word is removed and the item joins the cited list. */
  readonly item?: DashboardItem;
};

const groups = (): readonly { readonly kind: ItemKind; readonly heading: string }[] => [
  { heading: chatText("suggestionQuestions"), kind: "question" },
  { heading: chatText("suggestionApprovals"), kind: "approval" },
  { heading: chatText("suggestionCards"), kind: "card" },
];

/** The `%` list's rows for the word typed so far: `matchItems`' ranking, grouped by kind (questions, approvals, cards). */
export function itemSuggestions(
  items: readonly DashboardItem[],
  query: string,
): readonly Suggestion[] {
  const matched = matchItems(items, query);
  return groups().flatMap(({ heading, kind }) =>
    matched
      .filter((item) => item.kind === kind)
      .map((item) => ({
        detail: [item.title, item.facts[0]].filter((part) => part !== undefined).join(" · "),
        group: heading,
        insert: "",
        item,
        key: `${kind}:${item.ref}`,
        label: `%${item.ref}`,
      })),
  );
}
