import type { TodoCounts } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import {
  chipSummary,
  dimSummary,
  type FilterDim,
  filterTallies,
  inboxDims,
  sameValues,
} from "@overlord/core/inbox/filters";
import { needsReplyOn, withNeedsReply } from "@overlord/core/inbox/view";
import { sameFilters, setColumnFilter } from "@overlord/core/table/filters";
import type { View } from "@overlord/core/table/view";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { ChevronDownIcon, ReplyIcon, RotateCcwIcon } from "lucide-react";
import type { ReactNode } from "react";
import { SourceMark } from "@/components/SourceMark";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FilterValueRow } from "@/features/table/filters";
import { inboxFiltersText } from "./filters.i18n";

/** The two filters that stay on the bar: what needs the owner, and how pressing it is. The rest wait in More filters. */
const PRIMARY: Readonly<Record<string, true>> = { band: true, level: true };

/**
 * The filters whose chip, on a phone, shows only what is chosen ("Needs you +2"): the values say which filter it is, and
 * the word saved lets Priority fit the first screen. The word stays in the button's name.
 */
const BARE_ON_PHONE: Readonly<Record<string, true>> = { band: true };

/** One filter of the bar with its mark: `inboxDims`' own, the Source filter's with its scout's icon. */
function markOf(dim: FilterDim): ((value: string) => ReactNode) | undefined {
  // The workspace's scout icons (Settings → Integrations), decorative: the row names the source.
  return dim.id === "source" ? (v) => <SourceMark channel={v} decorative /> : undefined;
}

/**
 * One filter's values as checkable rows, each with how many todos it holds under the other filters. A status filter
 * hides the states nothing holds (unless chosen): a zero there is noise to the owner, not a choice to make.
 */
function FilterValues({
  dim,
  chosen,
  counted,
  hideEmpty,
  onChoose,
}: {
  readonly dim: FilterDim;
  readonly chosen: readonly string[];
  readonly counted: Readonly<Record<string, number>> | undefined;
  readonly hideEmpty: boolean;
  readonly onChoose: (values: string[]) => void;
}) {
  const shown = dim.values.filter(
    (value) =>
      !hideEmpty || counted === undefined || chosen.includes(value) || (counted[value] ?? 0) > 0,
  );
  return (
    <>
      {shown.map((value) => (
        <FilterValueRow
          chosen={chosen}
          count={counted?.[value] ?? 0}
          key={value}
          mark={markOf(dim)?.(value)}
          name={dim.name(value)}
          onChoose={onChoose}
          value={value}
        />
      ))}
      {chosen.length > 0 ? (
        <>
          <DropdownMenuSeparator />
          <DropdownMenuItem onClick={() => onChoose([])}>
            {inboxFiltersText("showAll")}
          </DropdownMenuItem>
        </>
      ) : null}
    </>
  );
}

/**
 * A filter's own button on the bar: its values checked or not, under the label and what is chosen. It is tinted only
 * while it narrows the view: values chosen that are not the filter's default (`base`), so the default view reads as the
 * plain page it is.
 */
function FilterMenu({
  dim,
  chosen,
  base,
  counted,
  onChoose,
}: {
  readonly dim: FilterDim;
  readonly chosen: readonly string[];
  readonly base: readonly string[] | undefined;
  readonly counted: Readonly<Record<string, number>> | undefined;
  readonly onChoose: (values: string[]) => void;
}) {
  const on = chosen.length > 0;
  const narrowing = on && !sameValues(chosen, base);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            className={cn(
              "max-w-64 shrink-0",
              narrowing &&
                "border-accent-border bg-accent text-accent-foreground hover:bg-accent/80",
            )}
            size="header"
            // i18n-ignore: button variants
            variant={narrowing ? "outline" : "ghost"}
          >
            <span
              className={cn(
                on ? "font-normal" : "font-normal text-muted-foreground",
                BARE_ON_PHONE[dim.id] === true && "max-sm:sr-only",
              )}
            >
              {dim.label}
              <span className="sr-only">:</span>
            </span>{" "}
            <span className="min-w-0 truncate font-medium" title={dimSummary(dim, chosen)}>
              {chipSummary(dim, chosen)}
            </span>
            <ChevronDownIcon aria-hidden="true" className="size-3.5 opacity-70" />
          </Button>
        }
      />
      <DropdownMenuContent align="start" className="max-h-96 min-w-56">
        <DropdownMenuGroup>
          <DropdownMenuLabel>{dim.label}</DropdownMenuLabel>
          <FilterValues
            chosen={chosen}
            counted={counted}
            dim={dim}
            hideEmpty={dim.id === "state"}
            onChoose={onChoose}
          />
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/**
 * The rest of the filters behind one button, each a submenu that says what it holds. A button on the bar counts the
 * filters chosen here, so a filter set out of sight still shows that it narrows the view.
 */
function MoreFilters({
  dims,
  view,
  tallies,
  onView,
}: {
  readonly dims: readonly FilterDim[];
  readonly view: View;
  readonly tallies: Readonly<Record<string, Readonly<Record<string, number>> | undefined>>;
  readonly onView: (view: View) => void;
}) {
  const active = dims.filter((dim) => (view.filters[dim.id] ?? []).length > 0).length;
  const on = active > 0;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            className={cn(
              "shrink-0",
              on && "border-accent-border bg-accent text-accent-foreground hover:bg-accent/80",
            )}
            size="header"
            // i18n-ignore: button variants
            variant={on ? "outline" : "ghost"}
          >
            {inboxFiltersText("moreFilters")}
            {on ? <span className="font-medium tabular-nums">{active}</span> : null}
            <ChevronDownIcon aria-hidden="true" className="size-3.5 opacity-70" />
          </Button>
        }
      />
      <DropdownMenuContent align="start" className="min-w-56">
        {dims.map((dim) => {
          const chosen = view.filters[dim.id] ?? [];
          return (
            <DropdownMenuSub key={dim.id}>
              <DropdownMenuSubTrigger label={dim.label}>
                <span className={chosen.length > 0 ? "" : "text-muted-foreground"}>
                  {dim.label}
                </span>
                <span className="ml-auto min-w-0 truncate pl-3 text-xs text-muted-foreground">
                  {chipSummary(dim, chosen)}
                </span>
              </DropdownMenuSubTrigger>
              <DropdownMenuSubContent className="max-h-96 min-w-56">
                <DropdownMenuGroup>
                  <DropdownMenuLabel>{dim.label}</DropdownMenuLabel>
                  <FilterValues
                    chosen={chosen}
                    counted={tallies[dim.id]}
                    dim={dim}
                    hideEmpty={dim.id === "state"}
                    onChoose={(values) => onView(setColumnFilter(view, dim.id, values))}
                  />
                </DropdownMenuGroup>
              </DropdownMenuSubContent>
            </DropdownMenuSub>
          );
        })}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/**
 * The Needs reply filter's chip: on, the page shows the inbound messages the messaging scouts found that the user can
 * still act on, grouped by where each stands on its reply (`NEEDS_REPLY_VIEW`); off, the default view again. It reads on
 * while the view's filters are its own, however the user got there.
 */
function NeedsReplyChip({
  view,
  onView,
  vocab,
}: {
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly vocab: Vocab;
}) {
  const on = needsReplyOn(view);
  return (
    <Button
      aria-pressed={on}
      className={cn(
        "shrink-0",
        on && "border-accent-border bg-accent text-accent-foreground hover:bg-accent/80",
      )}
      onClick={() => onView(withNeedsReply(view, !on))}
      size="header"
      title={
        on
          ? inboxFiltersText("needsReplyOn", { todo: word(vocab, "todo") })
          : inboxFiltersText("needsReplyOff")
      }
      // i18n-ignore: button variants
      variant={on ? "outline" : "ghost"}
    >
      <ReplyIcon aria-hidden="true" />
      {inboxFiltersText("needsReply")}
    </Button>
  );
}

/**
 * The Messages page's filters: the Needs reply chip first, then Attention and Priority as buttons under the header, the
 * rest (State, Age, Committed, Source) in More filters. Each is a multi-select counted by the server under every other
 * filter (one filter's values ORed, the filters ANDed), all in the URL. Reset brings back the default (the actionable
 * todos) once the view strays from it.
 */
export function InboxFilters({
  view,
  onView,
  counts,
  vocab,
  defaults,
}: {
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly counts: TodoCounts | undefined;
  readonly vocab: Vocab;
  readonly defaults: View["filters"];
}) {
  const tallies = filterTallies(counts);
  const changed = !sameFilters(view.filters, defaults);
  const dims = inboxDims(vocab, counts);
  const primary = dims.filter((dim) => PRIMARY[dim.id] === true);
  const more = dims.filter((dim) => PRIMARY[dim.id] !== true);
  return (
    // On a phone the bar is one row that scrolls sideways under the edge padding, its right edge fading so a chip past
    // it reads as more to scroll to, never two rows: the first todo stays within the first screen.
    // biome-ignore lint/a11y/useSemanticElements: a group of filter buttons, not a form to submit.
    <div
      aria-label={inboxFiltersText("filters")}
      className="flex shrink-0 flex-wrap items-center gap-2 max-sm:-mx-4 max-sm:-my-1 max-sm:flex-nowrap max-sm:overflow-x-auto max-sm:px-4 max-sm:py-1 max-sm:[mask-image:linear-gradient(to_right,#000_calc(100%_-_2rem),transparent)] max-sm:[scrollbar-width:none]"
      role="group"
    >
      <NeedsReplyChip onView={onView} view={view} vocab={vocab} />
      {primary.map((dim) => (
        <FilterMenu
          base={defaults[dim.id]}
          chosen={view.filters[dim.id] ?? []}
          counted={tallies[dim.id]}
          dim={dim}
          key={dim.id}
          onChoose={(values) => onView(setColumnFilter(view, dim.id, values))}
        />
      ))}
      <MoreFilters dims={more} onView={onView} tallies={tallies} view={view} />
      {changed ? (
        <Button
          className="shrink-0"
          onClick={() =>
            onView(
              needsReplyOn(view) ? withNeedsReply(view, false) : { ...view, filters: defaults },
            )
          }
          size="header"
          variant="ghost"
        >
          <RotateCcwIcon /> {inboxFiltersText("reset")}
        </Button>
      ) : null}
    </div>
  );
}
