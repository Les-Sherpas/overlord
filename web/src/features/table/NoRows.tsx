import { hiddenBy } from "@overlord/core/table/filters";
import type { View } from "@overlord/core/table/view";
import { FilterXIcon, XIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { EmptyState, type EmptyStateContent } from "../../components/molecules/EmptyState";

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
  readonly empty: EmptyStateContent;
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
        readonly none?: EmptyStateContent | undefined;
        readonly defaults?: View["filters"] | undefined;
      }
    | undefined;
}) {
  const defaults = remote?.defaults;
  const { by, own, searched } = hiddenBy(view, filterable, remote !== undefined, defaults);
  if (total === 0 && (by === "" || remote?.empty === true)) {
    return <EmptyState {...(remote?.empty !== true && remote?.none ? remote.none : empty)} />;
  }
  return (
    <EmptyState
      action={
        by === "" ? undefined : (
          <Button
            className="pointer-coarse:h-11"
            onClick={() => onView({ ...view, filters: own, q: "" })}
            size="dense"
            variant="outline"
          >
            <XIcon /> {defaults === undefined ? "Clear filters" : "Reset filters"}
          </Button>
        )
      }
      description={
        remote === undefined
          ? `${total} ${noun(total)} ${total === 1 ? "is" : "are"} hidden${by === "" ? "" : ` by the ${by}`}.`
          : `Nothing matches the ${by}.`
      }
      icon={<FilterXIcon />}
      title={searched ? `No ${noun(0)} match “${view.q}”` : `No ${noun(0)} match`}
    />
  );
}
