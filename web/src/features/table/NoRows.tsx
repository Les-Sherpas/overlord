import { hiddenBy } from "@overlord/core/table/filters";
import type { View } from "@overlord/core/table/view";
import { FilterXIcon, XIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { TableEmpty, type TableEmptyContent } from "./TableEmpty";
import { tableText } from "./table.i18n";

const HIDDEN_BY = {
  both: "hiddenByBoth",
  filters: "hiddenByFilters",
  search: "hiddenBySearch",
} as const;

const NOTHING = {
  both: "nothingBoth",
  filters: "nothingFilters",
  search: "nothingSearch",
} as const;

/**
 * The table's place with no row drawn: the page's own empty state when no row exists, else how many rows the search
 * and filters hide, with Clear filters (search and filters only: the grouping and sort stay).
 */
export function NoRows({
  empty,
  filterable,
  total,
  noun,
  view,
  onView,
  remote,
}: {
  readonly empty: TableEmptyContent;
  /** The columns with a filter menu: a remote list's other filters are its page's own. */
  readonly filterable: readonly string[];
  readonly total: number;
  readonly noun: (count: number) => string;
  readonly view: View;
  readonly onView: (view: View) => void;
  /** A server-driven list: `total` is already what the search and the filters leave, never a count to hide. */
  readonly remote?:
    | {
        readonly empty?: boolean;
        readonly none?: TableEmptyContent | undefined;
        readonly defaults?: View["filters"] | undefined;
      }
    | undefined;
}) {
  const defaults = remote?.defaults;
  const { by, filtered, own, searched } = hiddenBy(
    view,
    filterable,
    remote !== undefined,
    defaults,
  );
  const which = searched && filtered ? "both" : searched ? "search" : "filters";
  if (total === 0 && (by === "" || remote?.empty === true)) {
    return <TableEmpty {...(remote?.empty !== true && remote?.none ? remote.none : empty)} />;
  }
  return (
    <TableEmpty
      action={
        by === "" ? undefined : (
          <Button
            className="pointer-coarse:h-11"
            onClick={() => onView({ ...view, filters: own, q: "" })}
            size="sm"
            variant="outline"
          >
            <XIcon /> {tableText(defaults === undefined ? "clearFilters" : "resetFilters")}
          </Button>
        )
      }
      description={
        remote === undefined
          ? tableText(by === "" ? "hidden" : HIDDEN_BY[which], { count: total, noun: noun(total) })
          : tableText(NOTHING[which])
      }
      icon={<FilterXIcon />}
      title={
        searched
          ? tableText("noMatchQuery", { nouns: noun(0), q: view.q })
          : tableText("noMatch", { nouns: noun(0) })
      }
    />
  );
}
