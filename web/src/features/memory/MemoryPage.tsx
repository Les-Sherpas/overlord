import type { MemoryRow } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import {
  excerpt,
  RANGES,
  type RangeId,
  SOURCE_ORDER,
  scoreLine,
  sourceLabel,
} from "@overlord/core/memory/rows";
import { useMemoryPage } from "@overlord/core/memory/useMemoryPage";
import { useNow } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { agoPast, LOCALE, msOf } from "@overlord/core/time";
import { Link } from "@tanstack/react-router";
import { BrainIcon, SearchIcon, Trash2Icon, XIcon } from "lucide-react";
import { useState } from "react";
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
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { PageHeader } from "@/features/shell/PageHeader";
import { TableEmpty } from "@/features/table/TableEmpty";
import { WorkspacePage } from "@/features/workspace/Page";
import { followInApp } from "@/lib/links";

/** One memory row: its source and reference, when it was written, its text cut with an expander, and how it ranked. */
function MemoryRowView({
  row,
  project,
  now,
  onDelete,
}: {
  readonly row: MemoryRow;
  readonly project: string;
  readonly now: number;
  readonly onDelete: (row: MemoryRow) => void;
}) {
  const [open, setOpen] = useState(false);
  const { shown, cut } = excerpt(row.text);
  const scores = scoreLine(row);
  return (
    <li className="flex flex-col gap-2 border-b px-4 py-3 last:border-b-0">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
        {row.rank === null ? null : (
          <span className="font-medium text-foreground tabular-nums">#{row.rank}</span>
        )}
        <Badge variant="secondary">{row.source}</Badge>
        {row.subject === null ? null : (
          <Link
            className="font-mono text-foreground underline-offset-4 hover:underline"
            search={{ project, task: row.subject }}
            to="/tasks"
          >
            {row.subject}
          </Link>
        )}
        <span className="min-w-0 truncate font-mono">{row.reference}</span>
        <time
          dateTime={new Date(msOf(row.ts)).toISOString()}
          title={new Date(msOf(row.ts)).toLocaleString(LOCALE)}
        >
          {agoPast(msOf(row.ts), now)}
        </time>
        <span className="ml-auto">
          {row.deletable ? (
            <Button
              aria-label={`Delete memory row ${row.id}`}
              onClick={() => onDelete(row)}
              size="xs"
              variant="ghost"
            >
              <Trash2Icon />
              Delete
            </Button>
          ) : null}
        </span>
      </div>
      <p className="text-sm break-words whitespace-pre-wrap">{open ? row.text : shown}</p>
      {cut ? (
        <button
          className="w-fit text-xs text-muted-foreground underline-offset-4 hover:underline"
          onClick={() => setOpen(!open)}
          type="button"
        >
          {open ? "Show less" : "Show all"}
        </button>
      ) : null}
      {scores === null ? null : (
        <p className="text-2xs text-muted-foreground tabular-nums">{scores}</p>
      )}
    </li>
  );
}

/**
 * The Memory page: what the workspace's local memory holds. A search box ranks rows as `overlord memory search` does
 * (each hit shows the scores that placed it); without a search they list newest first. Sources and a time range
 * narrow either. A retained row can be deleted after a confirmation; rows indexed from a ticket, note, pin or
 * transcript show why they stay. While `memory.backend` is off or hindsight, the page says so instead of listing.
 */
export function MemoryPage({
  project,
  vocab,
  open,
  hrefOf,
}: {
  readonly project: string;
  readonly vocab: Vocab;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
}) {
  const nowMs = useNow();
  const m = useMemoryPage(project, () => Date.now());
  const [deleteFailure, setDeleteFailure] = useState<string | null>(null);
  const { page } = m;
  const unavailable = page !== undefined && page.backend !== "local";
  const settings: PanelLink = { search: { project, section: "sessions" }, to: "/settings" };
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={vocab}>
      <div className="flex min-h-full flex-col gap-4">
        <PageHeader title="Memory" />
        {unavailable ? (
          <TableEmpty
            action={
              <a
                className={buttonVariants({ variant: "outline" })}
                href={hrefOf(settings)}
                onClick={(event) => followInApp(event, () => open(settings))}
              >
                Change in Settings
              </a>
            }
            description={page.reason}
            icon={<BrainIcon />}
            title={page.backend === "off" ? "Memory is off" : "Memory lives in Hindsight"}
          />
        ) : (
          <>
            <form
              className="flex flex-wrap items-center gap-2"
              onSubmit={(event) => {
                event.preventDefault();
                m.submit();
              }}
            >
              <div className="relative min-w-56 flex-1">
                <SearchIcon className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" />
                <Input
                  aria-label="Search memory"
                  className="pl-8"
                  onChange={(event) => m.setDraft(event.target.value)}
                  placeholder="Search by keyword and meaning"
                  value={m.draft}
                />
              </div>
              <Button type="submit">Search</Button>
              {m.searched === "" ? null : (
                <Button onClick={m.clear} type="button" variant="ghost">
                  <XIcon />
                  Clear
                </Button>
              )}
            </form>
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
              <ToggleGroup
                aria-label="Source"
                multiple
                onValueChange={(next) => {
                  for (const source of SOURCE_ORDER) {
                    if (next.includes(source) !== m.sources.includes(source)) {
                      m.toggleSource(source);
                    }
                  }
                }}
                size="sm"
                spacing={1}
                value={[...m.sources]}
                variant="button"
              >
                {SOURCE_ORDER.map((source) => (
                  <ToggleGroupItem key={source} value={source}>
                    {sourceLabel(source, vocab)}
                  </ToggleGroupItem>
                ))}
              </ToggleGroup>
              <ToggleGroup
                aria-label="Time range"
                onValueChange={(next) => m.setRange((next[0] as RangeId | undefined) ?? "any")}
                size="sm"
                spacing={1}
                value={[m.range]}
                variant="button"
              >
                {RANGES.map((range) => (
                  <ToggleGroupItem key={range.id} value={range.id}>
                    {range.label}
                  </ToggleGroupItem>
                ))}
              </ToggleGroup>
            </div>
            {m.failure === null ? null : (
              <p className="text-sm text-destructive" role="alert">
                {m.failure}
              </p>
            )}
            {page === undefined ? null : (
              <>
                <p className="text-xs text-muted-foreground tabular-nums">
                  {page.query === ""
                    ? `${page.total} of ${page.docs} rows, newest first`
                    : `${page.rows.length} hits for “${page.query}” among ${page.docs} rows`}
                  {page.vector === null || page.vector === "used"
                    ? ""
                    : ` · meaning ${page.vector}`}
                  {page.rerank === null || page.rerank === "used" ? "" : ` · rerank ${page.rerank}`}
                </p>
                <p className="text-xs text-muted-foreground">
                  Only retained rows can be deleted. The other rows are indexed from their own
                  record: the next index pass would write them again.
                </p>
                {page.rows.length === 0 ? (
                  <TableEmpty
                    description={
                      page.query === ""
                        ? "No row matches these filters."
                        : "Nothing in memory matches this search under these filters."
                    }
                    icon={<BrainIcon />}
                    title="No rows"
                  />
                ) : (
                  <ul aria-label="Memory rows" className="rounded-lg border bg-card">
                    {page.rows.map((row) => (
                      <MemoryRowView
                        key={row.id}
                        now={nowMs}
                        project={project}
                        onDelete={(r) => {
                          setDeleteFailure(null);
                          m.ask(r);
                        }}
                        row={row}
                      />
                    ))}
                  </ul>
                )}
              </>
            )}
          </>
        )}
      </div>
      <AlertDialog
        onOpenChange={(next) => (next ? undefined : m.ask(null))}
        open={m.asking !== null}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Delete this memory row?</AlertDialogTitle>
            <AlertDialogDescription>
              It leaves memory for good: no recall or search returns it again.
            </AlertDialogDescription>
          </AlertDialogHeader>
          {m.asking === null ? null : (
            <p className="line-clamp-4 rounded-md bg-muted px-3 py-2 text-sm break-words">
              {excerpt(m.asking.text, 200).shown}
            </p>
          )}
          {deleteFailure === null ? null : (
            <p className="text-sm text-destructive" role="alert">
              {deleteFailure}
            </p>
          )}
          <AlertDialogFooter>
            <AlertDialogCancel>Keep it</AlertDialogCancel>
            <Button
              onClick={() => void m.confirmDelete().then(setDeleteFailure)}
              variant="destructive"
            >
              Delete row
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </WorkspacePage>
  );
}
