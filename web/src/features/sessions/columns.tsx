import type { AskJson, TableTicket } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { plainLine } from "@overlord/core/markdown/plainLine";
import { ACTIVITIES, activityWord } from "@overlord/core/sessions/activity";
import { attentionOf } from "@overlord/core/sessions/attention";
import { ciFailed, ciRunning } from "@overlord/core/sessions/ciProgress";
import { linkDetail, linksSortValue } from "@overlord/core/sessions/links";
import { progressText } from "@overlord/core/sessions/progress";
import { heldMark, type PanelRow, type SubjectRow } from "@overlord/core/sessions/rows";
import { stalledReason } from "@overlord/core/sessions/stagnation";
import { isOpen } from "@overlord/core/sessions/status";
import { waitReason } from "@overlord/core/sessions/tag";
import { waitingLine, waitingOf } from "@overlord/core/sessions/waiting";
import { agoPast, instant, spanShort } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { TriangleAlertIcon } from "lucide-react";
import { CopyText } from "@/components/CopyText";
import { Badge } from "@/components/ui/badge";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { COL } from "@/features/table/columnScale";
import { type Col, oneOf } from "@/features/table/features";
import type { InAppLink } from "@/lib/links";
import { AskChip } from "./AskChip";
import { ActivityDot } from "./activity";
import { CiProgress } from "./CiProgress";
import { ticketColumnsText } from "./columns.i18n";
import { LinksCell } from "./LinksCell";
import { NodeBadge } from "./NodeBadge";
import { ProgressBar } from "./progress";
import { TaskMenu } from "./TaskMenu";
import { StateTag } from "./tag";
import { WaitingLine } from "./waiting";

/** The bands the table groups its tickets in, in its order: the open ones, then the closed ones. */
const BANDS = ["open", "closed"] as const;
type Band = (typeof BANDS)[number];

/** A band's name, as its group row says it. */
function bandWord(band: Band, vocab: Vocab): string {
  const tickets = word(vocab, "ticket", { many: true });
  switch (band) {
    case "open":
      return ticketColumnsText("openBand", { tickets });
    case "closed":
      return ticketColumnsText("closedBand", { tickets });
    default:
      return band satisfies never;
  }
}

/** What the table needs beyond the rows. */
type PanelColumnsOpts = {
  readonly vocab: Vocab;
  readonly now: number;
  readonly asks: readonly AskJson[];
  /** A ticket's panel as a link, by slug: the ticket a row waits behind. */
  readonly ticketLink: (slug: string) => InAppLink;
  /** Whether the `panel.section.progress` flag is on: off leaves the Progress column out of the table entirely. */
  readonly progress: boolean;
};

/**
 * The title cell: its session's activity as a dot (`ActivityDot`) before the title, the title in full (it wraps, never
 * cuts), then muted what the watcher last summed up, led by when it did, wrapped to two lines at most: the summary is the
 * line that yields, the age leads it so it always shows. Both lines start past the dot. A held summary
 * (`SubjectRow.held`) reads dimmed, its time "as of …", with what stopped it on hover. A ticket's open alerts stay off
 * the table (the ticket's side panel and the logs keep them), but for a stalled one: a small chip after the title, its
 * reason on hover.
 */
function TitleCell({
  row,
  now,
  vocab,
}: {
  readonly row: SubjectRow;
  readonly now: number;
  readonly vocab: Vocab;
}) {
  const summary = plainLine(row.state?.summary ?? "");
  const at = summary === "" ? null : (row.subject.watcher?.last_ok ?? null);
  const stalled = stalledReason(row.subject);
  let ageWord = "";
  if (at !== null) {
    ageWord = ticketColumnsText(row.held ? "asOf" : "updated", { ago: agoPast(at, now) });
  }
  return (
    <span className="flex min-w-0 items-start gap-2">
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex min-w-0 flex-wrap items-start gap-x-1.5 gap-y-1">
          <span className="min-w-0 font-medium [overflow-wrap:anywhere]">{row.subject.title}</span>
          {stalled === null ? null : (
            <Badge data-slot="task-stalled" title={stalled} variant="secondary">
              {ticketColumnsText("stalled")}
            </Badge>
          )}
          {row.node === null ? null : <NodeBadge node={row.node} />}
        </span>
        <span
          className={`line-clamp-2 min-w-0 text-xs text-muted-foreground ${row.held ? "italic" : ""}`}
          title={summary === "" ? undefined : summary}
        >
          {at === null ? null : (
            <span
              className="text-subtle-foreground tabular-nums"
              title={
                row.held
                  ? ticketColumnsText("lastState", { mark: heldMark(row.subject, now) })
                  : undefined
              }
            >
              {ageWord} ·{" "}
            </span>
          )}
          {summary === "" ? "\u00a0" : summary}
        </span>
      </span>
      {/* After the title in the DOM, so a screen reader names the task before its session's activity; drawn first. */}
      <ActivityDot
        activity={row.activity}
        className="order-first mt-1.5"
        incident={row.incident}
        stuck={attentionOf(row) === "warn"}
        vocab={vocab}
      />
    </span>
  );
}

/** A watcher's progress: the bar and its percentage on one line, a warning when it is behind or failing, and when it
 * last wrote, the model's confidence and the state tags (now and before) in the tooltip. Dimmed while held, the tooltip
 * opening with its mark. A dash for a row with no state yet. */
function ProgressCell({
  watcher,
  row,
  now,
}: {
  readonly watcher: NonNullable<TableTicket["watcher"]>;
  readonly row: SubjectRow;
  readonly now: number;
}) {
  const state = row.state;
  if (state === null) {
    return <span className="text-subtle-foreground">—</span>;
  }
  let tone: "held" | "warn" | "ok" = watcher.stale ? "warn" : "ok";
  if (row.held) {
    tone = "held";
  }
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <span className="inline-flex min-w-0 items-center gap-1.5">
            <ProgressBar
              confidence={state.confidence.value}
              progress={state.progress}
              tone={tone}
            />
            {watcher.stale ? (
              <TriangleAlertIcon
                aria-label={ticketColumnsText("watcherStale")}
                className="size-3.5 text-warn"
              />
            ) : null}
          </span>
        }
      />
      <TooltipContent>
        <span className="flex max-w-xs flex-col gap-0.5">
          {row.held ? (
            <span>{ticketColumnsText("lastState", { mark: heldMark(row.subject, now) })}</span>
          ) : watcher.last_ok === null ? null : (
            <span>{ticketColumnsText("updatedTitle", { ago: agoPast(watcher.last_ok, now) })}</span>
          )}
          <span>
            {ticketColumnsText("statusLine", {
              previous: state.previous_status,
              status: state.current_status,
              waiting: state.waiting_on ? ` · ${plainLine(state.waiting_on)}` : "",
            })}
          </span>
          <span>{progressText(state.progress, state.confidence.value)}</span>
          {state.confidence.reason === "" ? null : <span>{state.confidence.reason}</span>}
          {watcher.error === null ? null : (
            <span>{ticketColumnsText("lastError", { error: watcher.error })}</span>
          )}
        </span>
      </TooltipContent>
    </Tooltip>
  );
}

/**
 * What the Status column holds for an open ticket whose watcher wrote no state yet. Three words, so it never collides
 * with a watcher tag (`watcher/state.rs` `is_tag`: one or two words).
 */
function noState(): string {
  return ticketColumnsText("noStateYet");
}

/** `StatusReason` as one plain line, for a surface that cannot draw its link; null while the ticket progresses. */
function reasonWords(row: PanelRow): string | null {
  const tag = row.state?.current_status;
  const waiting = waitingOf(row);
  const told = plainLine(tag === undefined ? "" : waitReason(tag, row.state?.waiting_on));
  if (waiting !== null && (waiting.kind !== "unknown" || told === "")) {
    return waitingLine(waiting);
  }
  return told === "" ? null : told;
}

/** The links of an open ticket whose checks run or failed: what the Status column's first line says. */
function ciLinks(row: PanelRow) {
  return isOpen(row.subject)
    ? row.subject.links.filter((link) => ciRunning(link.checks) || ciFailed(link.checks))
    : [];
}

/**
 * The CI progress of each of the row's pull requests whose checks run or failed, as the cell's first line: the reason
 * line moves into the element's list of checks, after the pull request it is about.
 */
function CiLines({ row }: { readonly row: PanelRow }) {
  const reason = reasonWords(row);
  return ciLinks(row).map((link) => (
    <CiProgress
      checks={link.checks}
      compact
      key={link.link}
      reason={[linkDetail(link).title, reason].filter((p) => p !== null).join(" · ")}
    />
  ));
}

/**
 * Why a ticket does not progress, the cell's first line when there is one: what it waits on while nobody works it
 * (`waitingOf`, overlordd's fact, its ticket linked), else the reason a `waiting` or `blocked` state gives
 * (`waitReason`). An unknown fact gives way to the state's own reason when it has one. Null while it progresses.
 */
function StatusReason({
  row,
  ticketLink,
}: {
  readonly row: PanelRow;
  readonly ticketLink: (slug: string) => InAppLink;
}) {
  const reason = statusReason(row);
  if (reason === null) {
    return null;
  }
  if (reason.waiting !== null) {
    return <WaitingLine lead ticketLink={ticketLink} waiting={reason.waiting} />;
  }
  const told = reason.told;
  return (
    <span className="max-w-full min-w-0 truncate text-xs font-medium" title={told}>
      {told}
    </span>
  );
}

/** The reason a row does not progress: overlordd's fact when it gives one, else the state's own words; null if none. */
function statusReason(row: PanelRow) {
  const tag = row.state?.current_status;
  const waiting = waitingOf(row);
  const told = plainLine(tag === undefined ? "" : waitReason(tag, row.state?.waiting_on));
  if (waiting !== null && (waiting.kind !== "unknown" || told === "")) {
    return { told, waiting };
  }
  return told === "" ? null : { told, waiting: null };
}

/** The row's asks, and the watcher's behind-or-failing mark when the Progress column that carries it is hidden. */
function StatusFlags({ row, stale }: { readonly row: PanelRow; readonly stale: boolean }) {
  return (
    <span className="inline-flex max-w-full min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1">
      <AskChip row={row} />
      {stale ? (
        <TriangleAlertIcon
          aria-label={ticketColumnsText("watcherStale")}
          className="size-3.5 text-warn"
        />
      ) : null}
    </span>
  );
}

/**
 * The status cell's last line: the state tag when the first line did not lead with it (`tag`, undefined otherwise),
 * then why its CI does not pass (`ciReason`), apart by a dot.
 */
function StatusAside({
  ciReason,
  row,
  tag,
}: {
  readonly ciReason: string | null;
  readonly row: PanelRow;
  readonly tag: string | undefined;
}) {
  return (
    <span className="inline-flex max-w-full min-w-0 items-baseline gap-1">
      {tag === undefined ? null : (
        <span className={cn("min-w-0", ciReason !== null && "max-w-[60%] shrink-0")}>
          <StateTag from={row.from} held={row.held} line="aside" tag={tag} />
        </span>
      )}
      {ciReason === null ? null : (
        <>
          {tag === undefined ? null : (
            <span aria-hidden="true" className="text-xs text-subtle-foreground">
              ·
            </span>
          )}
          <span className="min-w-0 truncate text-xs text-muted-foreground" title={ciReason}>
            {ciReason}
          </span>
        </>
      )}
    </span>
  );
}

/**
 * The Status cell, two lines, the first the fact that matters now and no chip: a pending ask first, a chip that opens
 * it (`AskChip`); then, in order, the CI progress of a pull request whose checks run or failed (`CiLines`, the reason
 * moved into its list), why the ticket does not progress (`StatusReason`), else the watcher's state tag in its own tone
 * (what the work is doing: `implementing`, `testing`). The second line is that state tag again, muted, whenever the
 * first line said something else. A state stored before the tags may hold a sentence, cut to the column with the whole
 * of it in its title. An open ticket with no state and nothing it waits on says so, muted; one whose watcher never
 * wrote a state because its calls fail says that instead, with the last failure, so a broken model route reads on the
 * row rather than as "no state yet" forever.
 * `staleMark` (the Progress column hidden by its flag) puts the watcher's behind-or-failing mark beside the first line,
 * so it stays in the table when the progress cell that otherwise carries it is gone.
 */
function StatusCell({
  row,
  ticketLink,
  staleMark,
}: {
  readonly row: PanelRow;
  readonly ticketLink: (slug: string) => InAppLink;
  readonly staleMark: boolean;
}) {
  const tag = row.state?.current_status;
  const stale = staleMark && row.subject.watcher?.stale === true;
  const failure =
    tag === undefined && isOpen(row.subject) ? (row.subject.watcher?.error ?? null) : null;
  const ci = ciLinks(row).length > 0;
  const reason = ci ? null : statusReason(row);
  const leadIsTag = !ci && reason === null && tag !== undefined;
  const ciReason = ci ? reasonWords(row) : null;
  return (
    <span className="flex min-w-0 flex-col items-start gap-0.5">
      {row.asks.length === 0 && !stale ? null : <StatusFlags row={row} stale={stale} />}
      {failure === null ? null : (
        <span
          className="line-clamp-3 max-w-full min-w-0 text-xs text-muted-foreground [overflow-wrap:anywhere]"
          data-slot="watcher-failure"
          title={failure}
        >
          {ticketColumnsText("watcherFailing", { failure })}
        </span>
      )}
      {ci ? (
        <CiLines row={row} />
      ) : reason !== null ? (
        <StatusReason row={row} ticketLink={ticketLink} />
      ) : leadIsTag ? (
        <StateTag from={row.from} held={row.held} line="lead" tag={tag} />
      ) : tag === undefined && isOpen(row.subject) && failure === null ? (
        <span className="text-xs text-subtle-foreground">{noState()}</span>
      ) : null}
      {(tag === undefined || leadIsTag) && ciReason === null ? null : (
        <StatusAside ciReason={ciReason} row={row} tag={leadIsTag ? undefined : tag} />
      )}
    </span>
  );
}

/**
 * A ticket's age, in short. A closed ticket's age counts from its close: its word rides before it at the desk, and a
 * phone's second line says it in `foldLabel`.
 */
function AgeCell({ age, row }: { readonly age: unknown; readonly row: PanelRow }) {
  return (
    <span className="text-xs text-muted-foreground tabular-nums">
      {row.subject.closed ? (
        <span className="max-sm:hidden">{ticketColumnsText("closedPrefix")}</span>
      ) : null}
      {typeof age === "number" && age > 0 ? spanShort(age) : "—"}
    </span>
  );
}

/**
 * The table's columns: the band and the order (grouping and sorting only), the ticket's id first (a button that copies
 * it), the ticket (the row's link: its panel, its session's activity as a dot before its title), its session's
 * activity again as a filter (never drawn), its status (the watcher's state tag, and under it why it does not
 * progress), the watcher's progress and the pull request,
 * its age (since its close, else its creation), and its menu. No column names the session that runs it. The progress
 * column is there only while the `panel.section.progress` flag is on (`opts.progress`); off, the column leaves the
 * array, so the table draws no empty column and no gap.
 */
export function panelColumns({
  vocab,
  now,
  asks,
  ticketLink,
  progress,
}: PanelColumnsOpts): Col<PanelRow>[] {
  const bandRank = (v: unknown) => BANDS.findIndex((b) => b === v);
  const activityRank = (v: unknown) => {
    const i = ACTIVITIES.findIndex((a) => a === v);
    return i === -1 ? ACTIVITIES.length : i;
  };
  return [
    {
      accessorFn: (r): Band => (r.status === "done" ? "closed" : "open"),
      id: "band",
      meta: {
        groupOnly: true,
        label: ticketColumnsText("band"),
        valueLabel: (v) => bandWord(BANDS[bandRank(v)] ?? "open", vocab),
      },
      sortFn: (a, b, id) => bandRank(a.getValue(id)) - bandRank(b.getValue(id)),
    },
    {
      accessorFn: (r) => r.order,
      id: "order",
      meta: { groupOnly: true, label: ticketColumnsText("order") },
      sortFn: "basic",
    },
    {
      accessorFn: (r) => r.subject.id ?? "",
      cell: ({ getValue }) => {
        const id = String(getValue());
        return id === "" ? null : <CopyText label={ticketColumnsText("id")} text={id} />;
      },
      id: "id",
      maxSize: COL.ID_CEILING_SHORT,
      meta: { from: "sm", label: ticketColumnsText("idHeader"), search: true },
      minSize: COL.ID_FLOOR,
      size: COL.ID,
      sortFn: "alphanumeric",
    },
    {
      accessorFn: (r) => r.subject.title,
      cell: ({ row }) => <TitleCell now={now} row={row.original} vocab={vocab} />,
      enableHiding: false,
      id: "name",
      meta: {
        label: word(vocab, "ticket", { sentence: true }),
        primary: true,
        search: true,
        sortWords: [ticketColumnsText("aToZ"), ticketColumnsText("zToA")],
      },
      minSize: COL.TITLE_FLOOR,
      sortFn: "text",
    },
    {
      // Drawn as the dot before the title; filtered, never a column. A closed ticket has none: the filter offers it as
      // "closed".
      accessorFn: (r) => r.activity ?? undefined,
      filterFn: oneOf,
      id: "activity",
      meta: {
        filter: true,
        groupOnly: true,
        label: ticketColumnsText("activity"),
        valueLabel: (v) => {
          const key = ACTIVITIES.find((a) => a === v);
          if (key !== undefined) {
            return activityWord(key, vocab);
          }
          return v === "" ? ticketColumnsText("closed") : v;
        },
      },
      sortFn: (a, b, id) => activityRank(a.getValue(id)) - activityRank(b.getValue(id)),
      sortUndefined: "last",
    },
    {
      // The watcher's tag, the filter's values; an open ticket with none yet holds `noState()`, so the column never reads
      // empty and a phone's second line keeps what its cell draws.
      accessorFn: (r) => r.state?.current_status ?? (isOpen(r.subject) ? noState() : undefined),
      cell: ({ row }) => (
        <StatusCell row={row.original} staleMark={!progress} ticketLink={ticketLink} />
      ),
      filterFn: oneOf,
      id: "status",
      // Its tags sort in the alphabet, which says nothing to a reader: the header sorts it, the View menu does not.
      meta: {
        aside: true,
        className: "align-top pt-2.5",
        filter: true,
        headerSortOnly: true,
        label: ticketColumnsText("status"),
        valueLabel: (v) => (v === "" ? ticketColumnsText("noState") : v),
      },
      minSize: COL.WORD,
      size: COL.STATUS,
      sortFn: "text",
      sortUndefined: "last",
    },
    ...(progress
      ? [
          {
            accessorFn: (r) => r.state?.progress,
            cell: ({ row }: { readonly row: { readonly original: PanelRow } }) => {
              const watcher = row.original.subject.watcher;
              return watcher === undefined ? null : (
                <ProgressCell now={now} row={row.original} watcher={watcher} />
              );
            },
            id: "progress",
            meta: {
              aside: true,
              className: "align-top pt-2.5",
              from: "lg",
              label: ticketColumnsText("progress"),
              sortWords: [ticketColumnsText("leastDone"), ticketColumnsText("mostDone")],
            },
            minSize: COL.BADGE_FLOOR,
            size: COL.BADGE,
            sortFn: "basic",
            sortUndefined: "last",
          } satisfies Col<PanelRow>,
        ]
      : []),
    {
      // Drawn under the title; searched, never a column.
      accessorFn: (r) => r.state?.summary ?? "",
      id: "summary",
      meta: { groupOnly: true, label: ticketColumnsText("summary"), search: true },
    },
    {
      // Drawn under the Status chip; searched, never a column.
      accessorFn: (r) => {
        const waiting = waitingOf(r);
        return `${waiting === null ? "" : waitingLine(waiting)} ${r.state?.waiting_on ?? ""}`.trim();
      },
      id: "waiting",
      meta: { groupOnly: true, label: ticketColumnsText("waitingOn"), search: true },
    },
    {
      accessorFn: (r) => r.subject.slug,
      id: "slug",
      meta: { groupOnly: true, label: ticketColumnsText("slug"), search: true },
    },
    {
      // Every pull request of the ticket, in any repository, as overlordd reads them (`Subject.links`), never from an
      // agent's text.
      accessorFn: (r) => linksSortValue(r.subject.links),
      cell: ({ row }) => <LinksCell links={row.original.subject.links} />,
      id: "pr",
      meta: { from: "lg", label: ticketColumnsText("pr") },
      minSize: COL.WORD,
      size: COL.LINK,
      sortFn: "basic",
      sortUndefined: "last",
    },
    {
      // The merge train its pull request is in (`subject.train`): the train that carries it, or the train its own pull
      // request is. A row in no train has no value, so the cell stays empty and the filter offers "none".
      accessorFn: (r) => r.subject.train ?? undefined,
      cell: ({ getValue }) => {
        const train = getValue();
        return train === undefined || train === null ? null : (
          <span className="font-mono text-xs text-subtle-foreground">#{String(train)}</span>
        );
      },
      filterFn: oneOf,
      id: "train",
      meta: { filter: true, from: "lg", label: ticketColumnsText("mergeTrain") },
      minSize: COL.NARROW,
      size: COL.WORD,
      sortFn: "basic",
      sortUndefined: "last",
    },
    {
      // Its age: since its close, else its creation. No span (unknown, or a clock ahead of this one) is no value: sorted
      // last, off a phone's second line.
      accessorFn: (r) => {
        const at = instant(r.subject.closed ?? r.subject.created);
        return at === null || at >= now ? undefined : now - at;
      },
      cell: ({ getValue, row }) => <AgeCell age={getValue()} row={row.original} />,
      id: "for",
      meta: {
        aside: true,
        className: "text-right",
        foldLabel: (r: PanelRow) =>
          r.subject.closed ? ticketColumnsText("closed") : ticketColumnsText("ageFold"),
        from: "sm",
        label: ticketColumnsText("age"),
        sortWords: [ticketColumnsText("newestFirst"), ticketColumnsText("oldestFirst")],
      },
      minSize: COL.ID,
      size: COL.COMPACT,
      sortFn: "basic",
      sortUndefined: "last",
    },
    {
      cell: ({ row }) => <TaskMenu asks={asks} ticket={row.original.subject} />,
      enableHiding: false,
      enableResizing: false,
      enableSorting: false,
      id: "actions",
      meta: {
        className: "px-1 text-right max-sm:w-14",
        label: ticketColumnsText("actions"),
        quiet: true,
      },
      size: COL.NARROW,
    },
  ];
}
