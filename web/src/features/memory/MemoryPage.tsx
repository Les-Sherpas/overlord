import type { MemoryRow, MemoryPage as Page } from "@overlord/api/client/types.gen";
import { MEMORY_PAGE } from "@overlord/api/memory/query";
import type { Vocab } from "@overlord/api/vocab";
import type { MemoryFilter } from "@overlord/core/memory/routeSearch";
import {
  countLine,
  excerpt,
  filterWords,
  RANGES,
  rangeLabel,
  rowSourceLabel,
  SOURCE_ORDER,
  scoreDetail,
  scoreLine,
  sourceLabel,
  unavailableSentence,
} from "@overlord/core/memory/rows";
import { type MemoryPageModel, useMemoryPage } from "@overlord/core/memory/useMemoryPage";
import { useNow } from "@overlord/core/now";
import { type PanelLink, ticketLink } from "@overlord/core/panel/context";
import { agoOrDay, fullDateTime, msOf } from "@overlord/core/time";
import { cn } from "cn";
import { BrainIcon, SearchIcon, Trash2Icon, TriangleAlertIcon, XIcon } from "lucide-react";
import { type RefObject, useEffect, useRef, useState } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import { PageHeader } from "@/components/page/PageHeader";
import { TAP_BAND_MIN_W } from "@/components/tapTarget";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button, buttonVariants } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Spinner } from "@/components/ui/spinner";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { TableEmpty } from "@/features/table/TableEmpty";
import { followInApp } from "@/lib/links";
import { isOneOf } from "@/lib/oneOf";
import { memoryText } from "./memory.i18n";

/** A text control drawn at its text, hit at 44px on touch by an invisible `after` (the row above and below are never reached). */
const TAP = `relative w-fit text-xs text-muted-foreground underline-offset-4 hover:underline ${TAP_BAND_MIN_W}`;

/** A busy control stays focusable (`aria-disabled`, not `disabled`) and at full contrast, its spinner saying it works. */
const BUSY_FOCUSABLE = "aria-busy:cursor-progress aria-disabled:not-aria-busy:opacity-50";

/**
 * One memory row: its source, its task or reference, when it was written, its text cut with an expander and, for a
 * search hit, how it ranked in words (the numbers behind a Why). A row that cannot be deleted says why behind a tap.
 */
function MemoryRowView({
  row,
  project,
  vocab,
  now,
  onDelete,
  open: go,
  hrefOf,
}: {
  readonly row: MemoryRow;
  readonly project: string;
  readonly vocab: Vocab;
  readonly now: number;
  readonly onDelete: (row: MemoryRow) => void;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
}) {
  const [open, setOpen] = useState(false);
  const [why, setWhy] = useState<"scores" | "kept" | null>(null);
  const { shown, cut } = excerpt(row.text);
  const scores = scoreLine(row);
  const kept = row.deletable ? null : row.undeletableReason;
  const at = msOf(row.ts);
  const toggleWhy = (next: "scores" | "kept") => setWhy(why === next ? null : next);
  const task = row.subject === null ? null : ticketLink(row.subject, project);
  return (
    <li className="flex flex-col gap-2 border-b px-4 py-3 last:border-b-0">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
        <Badge variant="secondary">{rowSourceLabel(row.source, vocab)}</Badge>
        {task === null ? (
          <span className="min-w-0 font-mono max-sm:break-all sm:truncate">{row.reference}</span>
        ) : (
          <a
            className={cn(TAP, "font-mono text-foreground")}
            href={hrefOf(task)}
            onClick={(event) => followInApp(event, () => go(task))}
          >
            {row.subject}
          </a>
        )}
        <time dateTime={new Date(at).toISOString()} title={fullDateTime(at)}>
          {agoOrDay(Math.min(at, now), now)}
        </time>
        <span className="ml-auto">
          {row.deletable ? (
            <Button
              aria-label={memoryText("deleteRowLabel", { id: row.id })}
              onClick={() => onDelete(row)}
              size="xs"
              variant="ghost"
            >
              <Trash2Icon />
              {memoryText("delete")}
            </Button>
          ) : null}
        </span>
      </div>
      <p className="max-w-[75ch] text-sm break-words whitespace-pre-wrap">
        {open ? row.text : shown}
      </p>
      {cut || kept !== null ? (
        <div className="flex flex-wrap gap-x-4 gap-y-1">
          {cut ? (
            <button
              aria-expanded={open}
              className={TAP}
              onClick={() => setOpen(!open)}
              type="button"
            >
              {memoryText(open ? "showLess" : "showAll")}
            </button>
          ) : null}
          {kept === null ? null : (
            <button
              aria-expanded={why === "kept"}
              className={TAP}
              onClick={() => toggleWhy("kept")}
              type="button"
            >
              {memoryText("whyStays")}
            </button>
          )}
        </div>
      ) : null}
      {scores === null ? null : (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <p className="text-2xs text-muted-foreground tabular-nums">{scores}</p>
          <button
            aria-expanded={why === "scores"}
            className={cn(TAP, "text-2xs")}
            onClick={() => toggleWhy("scores")}
            type="button"
          >
            {memoryText("why")}
          </button>
        </div>
      )}
      {why === "scores" ? (
        <p className="text-2xs text-muted-foreground tabular-nums">{scoreDetail(row)}</p>
      ) : null}
      {why === "kept" ? <p className="text-2xs text-muted-foreground">{kept}</p> : null}
    </li>
  );
}

/** The server's reason the page can't list, in its config terms, behind a Details tap under the plain sentence. */
function ReasonDetails({ reason }: { readonly reason: string }) {
  const [open, setOpen] = useState(false);
  return (
    <span className="mt-2 flex flex-col items-center gap-1">
      <button aria-expanded={open} className={TAP} onClick={() => setOpen(!open)} type="button">
        {memoryText("details")}
      </button>
      {open ? <span className="text-xs text-subtle-foreground">{reason}</span> : null}
    </span>
  );
}

/** A failed read's Retry: it stays where it is, busy, while the retry runs, so focus never leaves it. */
function RetryButton({
  retrying,
  onRetry,
  size,
}: {
  readonly retrying: boolean;
  readonly onRetry: () => void;
  readonly size?: "sm";
}) {
  return (
    <Button
      aria-busy={retrying}
      className={cn("shrink-0", BUSY_FOCUSABLE)}
      disabled={retrying}
      focusableWhenDisabled
      onClick={onRetry}
      size={size}
      variant="outline"
    >
      {retrying ? <Spinner aria-hidden="true" /> : null}
      {memoryText("retry")}
    </Button>
  );
}

/** Why a read failed, announced; while a retry runs it says so instead, so a failure that comes back is heard again. */
function FailureText({
  failure,
  retrying,
}: {
  readonly failure: string;
  readonly retrying: boolean;
}) {
  return (
    <>
      <span role="alert">{retrying ? "" : failure}</span>
      {retrying ? <span role="status">{memoryText("tryingAgain")}</span> : null}
    </>
  );
}

/**
 * The Source and Time range filters. On a phone both groups share one row that scrolls sideways under the edge padding,
 * its right edge fading (the Messages page's filter bar), so the first row stays within the first screen; a filter the page opens
 * with (Back, a link) is brought into view. `ref` is the row, where Clear filters puts focus back.
 */
function FilterChips({
  model,
  vocab,
  ref,
}: {
  readonly model: MemoryPageModel;
  readonly vocab: Vocab;
  readonly ref: RefObject<HTMLDivElement | null>;
}) {
  // "Any time" is pressed when nothing narrows, so it is not a filter to bring into view.
  useEffect(() => {
    const row = ref.current;
    const pressed = row?.querySelectorAll('[aria-pressed="true"]:not([data-default])');
    const last = pressed?.[pressed.length - 1];
    if (row === null || row === undefined || last === undefined) {
      return;
    }
    // 48px: past the row's 2rem fading edge.
    const over = last.getBoundingClientRect().right - (row.getBoundingClientRect().right - 48);
    if (over > 0) {
      row.scrollLeft += over;
    }
  }, [ref]);
  return (
    <div
      className="relative flex flex-wrap items-center gap-x-4 gap-y-2 max-sm:-mx-4 max-sm:-my-1 max-sm:flex-nowrap max-sm:gap-x-2 max-sm:overflow-x-auto max-sm:px-4 max-sm:py-1 max-sm:[mask-image:linear-gradient(to_right,#000_calc(100%_-_2rem),transparent)] max-sm:[scrollbar-width:none]"
      ref={ref}
    >
      <ToggleGroup
        aria-label={memoryText("source")}
        className="shrink-0"
        multiple
        onValueChange={(next) => model.setSources(SOURCE_ORDER.filter((s) => next.includes(s)))}
        size="sm"
        spacing={1}
        value={[...model.sources]}
        variant="button"
      >
        {SOURCE_ORDER.map((source) => (
          <ToggleGroupItem
            className="pointer-coarse:h-11 pointer-coarse:min-w-11"
            key={source}
            value={source}
          >
            {sourceLabel(source, vocab)}
          </ToggleGroupItem>
        ))}
      </ToggleGroup>
      <span aria-hidden="true" className="h-5 w-px shrink-0 bg-border sm:hidden" />
      <ToggleGroup
        aria-label={memoryText("timeRange")}
        className="shrink-0"
        onValueChange={(next) =>
          model.setRange(
            isOneOf(
              RANGES.map((range) => range.id),
              next[0],
            )
              ? next[0]
              : "any",
          )
        }
        size="sm"
        spacing={1}
        value={[model.range]}
        variant="button"
      >
        {RANGES.map((range) => (
          <ToggleGroupItem
            className="pointer-coarse:h-11 pointer-coarse:min-w-11"
            data-default={range.id === "any" ? "" : undefined}
            key={range.id}
            value={range.id}
          >
            <span className="max-sm:sr-only">{rangeLabel(range.id)}</span>
            <span aria-hidden="true" className="sm:hidden">
              {rangeLabel(range.id, true)}
            </span>
          </ToggleGroupItem>
        ))}
      </ToggleGroup>
    </div>
  );
}

/** What the page says while `memory.backend` is off or hindsight: why, and the way to Settings to change it. */
function MemoryUnavailable({
  page,
  settings,
  hrefOf,
  open,
}: {
  readonly page: Page;
  readonly settings: PanelLink;
  readonly hrefOf: (link: PanelLink) => string;
  readonly open: (link: PanelLink) => void;
}) {
  return (
    <TableEmpty
      action={
        <a
          className={buttonVariants({ variant: "outline" })}
          href={hrefOf(settings)}
          onClick={(event) => followInApp(event, () => open(settings))}
        >
          {memoryText("changeInSettings")}
        </a>
      }
      description={
        <>
          {unavailableSentence(page.backend)}
          {page.reason === null ? null : <ReasonDetails reason={page.reason} />}
        </>
      }
      icon={<BrainIcon />}
      title={memoryText(page.backend === "off" ? "off" : "remote")}
    />
  );
}

/** The search box with its clear button, and Search. */
function MemorySearchForm({
  model,
  searchBox,
  showClear,
}: {
  readonly model: MemoryPageModel;
  readonly searchBox: RefObject<HTMLInputElement | null>;
  readonly showClear: boolean;
}) {
  return (
    <form
      className="flex items-center gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        model.submit();
      }}
    >
      <div className="relative min-w-0 flex-1">
        <SearchIcon className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" />
        <Input
          aria-label={memoryText("searchMemory")}
          className={cn(
            "pl-8 [&::-webkit-search-cancel-button]:appearance-none",
            showClear && "pr-9",
          )}
          enterKeyHint="search"
          onChange={(event) => model.setDraft(event.target.value)}
          placeholder={memoryText("searchMemory")}
          ref={searchBox}
          type="search"
          value={model.draft}
        />
        {showClear ? (
          <Button
            aria-label={memoryText("clearSearch")}
            className="absolute top-1/2 right-0.5 -translate-y-1/2"
            onClick={() => {
              model.clear();
              searchBox.current?.focus();
            }}
            size="icon-xs"
            type="button"
            variant="ghost"
          >
            <XIcon />
          </Button>
        ) : null}
      </div>
      <Button className="shrink-0" type="submit">
        {memoryText("search")}
      </Button>
    </form>
  );
}

/**
 * The Memory page: what the workspace's local memory holds. A search box ranks rows as `overlord memory search` does
 * (each hit says in words how it ranked); without a search they list newest first, a page at a time. Sources and a
 * time range narrow either; the count line names those that hold. The search, sources and range are the route's
 * `filter`, changed through `onFilter`. A retained row can be deleted after a confirmation; rows indexed from a ticket,
 * note, pin or transcript say why they stay. While `memory.backend` is off or hindsight, the page says so instead.
 */
export function MemoryPage({
  project,
  vocab,
  open,
  hrefOf,
  filter,
  onFilter,
}: {
  readonly project: string;
  readonly vocab: Vocab;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly filter: MemoryFilter;
  readonly onFilter: (next: MemoryFilter) => void;
}) {
  const nowMs = useNow();
  const model = useMemoryPage(project, () => Date.now(), filter, onFilter);
  const searchBox = useRef<HTMLInputElement>(null);
  const chips = useRef<HTMLDivElement>(null);
  const { page } = model;
  const unavailable = page !== undefined && page.backend !== "local";
  const settings: PanelLink = { search: { project, section: "memory" }, to: "/settings" };
  const showClear = model.draft !== "" || model.searched !== "";
  const clearFilters = () => {
    model.clearFilters();
    chips.current?.querySelector<HTMLElement>("button")?.focus();
  };
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={vocab}>
      <div className="flex min-h-full flex-col gap-4">
        <PageHeader title={memoryText("memory")} />
        {unavailable ? (
          <MemoryUnavailable hrefOf={hrefOf} open={open} page={page} settings={settings} />
        ) : (
          <>
            <MemorySearchForm model={model} searchBox={searchBox} showClear={showClear} />
            <FilterChips model={model} ref={chips} vocab={vocab} />
            {page === undefined ? (
              model.failure === null ? (
                <p className="text-sm text-muted-foreground" role="status">
                  {memoryText("loading")}
                </p>
              ) : (
                <TableEmpty
                  action={<RetryButton onRetry={model.retry} retrying={model.retrying} />}
                  description={<FailureText failure={model.failure} retrying={model.retrying} />}
                  icon={<TriangleAlertIcon />}
                  title={memoryText("couldntRead")}
                />
              )
            ) : (
              <MemoryList
                clearFilters={clearFilters}
                hrefOf={hrefOf}
                model={model}
                open={open}
                page={page}
                project={project}
                vocab={vocab}
                nowMs={nowMs}
              />
            )}
          </>
        )}
      </div>
      <p aria-live="polite" className="sr-only" role="status">
        {model.notice}
      </p>
      <AlertDialog
        onOpenChange={(next) => (next || model.deleting ? undefined : model.ask(null))}
        open={model.asking !== null}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{memoryText("deleteConfirm")}</AlertDialogTitle>
            <AlertDialogDescription>{memoryText("deleteHint")}</AlertDialogDescription>
          </AlertDialogHeader>
          {model.asking === null ? null : (
            <p className="line-clamp-4 rounded-md bg-muted px-3 py-2 text-sm break-words">
              {excerpt(model.asking.text, 200).shown}
            </p>
          )}
          {model.deleteFailure === null ? null : <ErrorLine>{model.deleteFailure}</ErrorLine>}
          {/* While the delete runs both stay focusable, so focus never leaves the open dialog; the dialog refuses to
              close and the hook refuses a second delete. */}
          <AlertDialogFooter>
            <AlertDialogCancel aria-disabled={model.deleting} className={BUSY_FOCUSABLE}>
              {memoryText("keepIt")}
            </AlertDialogCancel>
            <Button
              aria-busy={model.deleting}
              className={BUSY_FOCUSABLE}
              disabled={model.deleting}
              focusableWhenDisabled
              onClick={() => void model.confirmDelete()}
              variant="destructive"
            >
              {model.deleting ? <Spinner aria-hidden="true" /> : null}
              {memoryText("deleteRow")}
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </WorkspacePage>
  );
}

/**
 * The read's answer: the count line (the filters that hold named in it, a spinner while a new read runs), a failure
 * to retry, the rows and Show more; "No rows" with Clear filters when nothing matches.
 */
function MemoryList({
  model,
  page,
  project,
  vocab,
  nowMs,
  open,
  hrefOf,
  clearFilters,
}: {
  readonly model: MemoryPageModel;
  readonly page: Page;
  readonly project: string;
  readonly vocab: Vocab;
  readonly nowMs: number;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly clearFilters: () => void;
}) {
  const { rows } = model;
  const none = rows.length === 0 && !model.loading;
  const filters = filterWords(model.sources, model.range, vocab);
  return (
    <>
      {/* Under "No rows" the count adds nothing to read, so it is only heard. */}
      <div className={cn("flex flex-wrap items-center gap-x-3 gap-y-1", none && "sr-only")}>
        <p
          aria-live="polite"
          className="flex items-center gap-1.5 text-xs text-muted-foreground tabular-nums"
          role="status"
        >
          {model.loading ? (
            <>
              <Spinner aria-hidden="true" className="size-3" />
              {memoryText("searching")}
            </>
          ) : none ? (
            memoryText("noRowsFound")
          ) : (
            countLine(page, rows.length, filters)
          )}
        </p>
        {model.filtered && !none ? (
          <button className={TAP} onClick={clearFilters} type="button">
            {memoryText("clearFilters")}
          </button>
        ) : null}
      </div>
      {model.failure === null ? null : (
        <div className="flex items-center gap-3 text-sm text-destructive">
          <p>
            <FailureText failure={model.failure} retrying={model.retrying} />
          </p>
          <RetryButton onRetry={model.retry} retrying={model.retrying} size="sm" />
        </div>
      )}
      {rows.length === 0 ? (
        <TableEmpty
          action={
            model.filtered ? (
              <Button onClick={clearFilters} variant="outline">
                {memoryText("clearFilters")}
              </Button>
            ) : undefined
          }
          description={
            filters === null
              ? memoryText(page.query === "" ? "empty" : "noMatch")
              : memoryText(page.query === "" ? "noMatchFiltered" : "noMatchSearchFiltered", {
                  filters,
                })
          }
          icon={<BrainIcon />}
          title={memoryText("noRows")}
        />
      ) : (
        <>
          <ul
            aria-busy={model.loading}
            aria-label={memoryText("rows")}
            className="rounded-lg border bg-card"
          >
            {rows.map((row) => (
              <MemoryRowView
                hrefOf={hrefOf}
                key={row.id}
                now={nowMs}
                onDelete={model.ask}
                open={open}
                project={project}
                row={row}
                vocab={vocab}
              />
            ))}
          </ul>
          {model.hasMore ? (
            <Button
              aria-busy={model.loadingMore}
              className="w-full"
              disabled={model.loadingMore}
              onClick={model.loadMore}
              variant="outline"
            >
              {model.loadingMore ? <Spinner aria-hidden="true" /> : null}
              {memoryText("showMore", { n: Math.min(MEMORY_PAGE, page.total - rows.length) })}
            </Button>
          ) : null}
        </>
      )}
    </>
  );
}
