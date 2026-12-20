import type { AskJson, TableTicket } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { plainLine } from "@overlord/core/markdown/plainLine";
import { ACTIVITIES, activityWord } from "@overlord/core/sessions/activity";
import { attentionOf } from "@overlord/core/sessions/attention";
import { ciFailed, ciRunning } from "@overlord/core/sessions/ciProgress";
import { linkDetail, linkEndedUnmerged, linksSortValue } from "@overlord/core/sessions/links";
import { progressText } from "@overlord/core/sessions/progress";
import {
  heldAt,
  heldMark,
  type PanelRow,
  type SubjectRow,
} from "@overlord/core/sessions/rows";
import { stalledReason } from "@overlord/core/sessions/stagnation";
import { isOpen } from "@overlord/core/sessions/status";
import {
  TASK_STATUSES,
  taskStatusKey,
  taskStatusKeyOf,
  taskStatusOf,
  taskStatusWord,
} from "@overlord/core/sessions/taskStatus";
import { agoPast, instant, spanShort } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { TriangleAlertIcon } from "lucide-react";
import { Badge } from "@/components/atoms/Badge";
import { CopyText } from "@/components/atoms/CopyText";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";
import { COL } from "@/features/table/columnScale";
import { type Col, oneOf } from "@/features/table/features";
import type { InAppLink } from "@/lib/links";
import { ActivityDot } from "./ActivityDot";
import { AskChip } from "./AskChip";
import { BlockedByChain } from "./BlockedByChain";
import { CiProgress } from "./CiProgress";
import { LinksCell } from "./LinksCell";
import { NodeBadge } from "./NodeBadge";
import { ProgressBar } from "./ProgressBar";
import { TaskMenu } from "./TaskMenu";
import type { WaitContext } from "@overlord/core/sessions/waitSentence";
import { TaskConditionLine, TaskStatusChip } from "./TaskStatusChip";

/** The bands the table groups its tickets in, in its order: the open ones, then the closed ones. */
const BANDS = ["open", "closed"] as const;
type Band = (typeof BANDS)[number];

/** A band's name, as its group row says it. */
function bandWord(band: Band, vocab: Vocab): string {
  const tickets = word(vocab, "ticket", { many: true });
  switch (band) {
    case "open":
      return `Open ${tickets}`;
    case "closed":
      return `Closed ${tickets}`;
    default:
      return band satisfies never;
  }
}

/** What the table needs beyond the rows. */
type PanelColumnsOpts = {
  readonly vocab: Vocab;
  readonly now: number;
  /** The page's wait context: the titles and the clock the wait sentences read (`waitContextOf`). */
  readonly waits: WaitContext;
  readonly asks: readonly AskJson[];
  /** A ticket's panel as a link, by slug: the ticket a row waits behind. */
  readonly ticketLink: (slug: string) => InAppLink;
  /** Whether the `panel.section.progress` flag is on: off leaves the Progress column out of the table entirely. */
  readonly progress: boolean;
  /** Each project's title by key (`PanelRead.projects`): the chip a ticket in one shows. */
  readonly projectTitles: ReadonlyMap<string, string>;
};

/**
 * The title cell: its session's activity as a dot (`ActivityDot`) before the title, the title in full (it wraps, never
 * cuts), then muted what the watcher last summed up, led by when it did, wrapped to two lines at most: the summary is the
 * line that yields, the age leads it so it always shows. Both lines start past the dot. A held summary
 * (`SubjectRow.held`) reads dimmed, led by what it waits on ("waiting on B12") or else its time "as of …", with when and
 * what stopped it on hover. A ticket's open alerts stay off
 * the table (the ticket's side panel and the logs keep them), but for a stalled one: a small chip after the title, its
 * reason on hover. A ticket in a project shows its title as an outline chip after the title, the word for project on
 * hover.
 */
function TitleCell({
  row,
  now,
  vocab,
  projectTitles,
}: {
  readonly row: SubjectRow;
  readonly now: number;
  readonly vocab: Vocab;
  readonly projectTitles: ReadonlyMap<string, string>;
}) {
  const project = row.subject.project ?? null;
  const summary = plainLine(row.state?.summary ?? "");
  const at = summary === "" ? null : (row.subject.watcher?.last_ok ?? null);
  const stalled = stalledReason(row.subject);
  const ageWord =
    at === null
      ? ""
      : row.held
        ? `as of ${agoPast(heldAt(row.subject), now)}`
        : `updated ${agoPast(at, now)}`;
  return (
    <span className="flex min-w-0 items-start gap-2">
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex min-w-0 flex-wrap items-start gap-x-1.5 gap-y-1">
          <span className="min-w-0 font-medium [overflow-wrap:anywhere]">{row.subject.title}</span>
          {stalled === null ? null : (
            <Badge data-slot="task-stalled" title={stalled} variant="secondary">
              Stalled
            </Badge>
          )}
          {project === null ? null : (
            <Badge
              data-slot="task-project"
              title={`${word(vocab, "ticket-project", { sentence: true })}: ${projectTitles.get(project) ?? project}`}
              variant="outline"
            >
              {projectTitles.get(project) ?? project}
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
              title={row.held ? `Last state, ${heldMark(row.subject, now)}` : undefined}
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
 * last wrote and the model's confidence in the tooltip. Dimmed while held, the tooltip opening with its mark. A dash for
 * a row with no state yet. */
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
  // A task still held at a full bar reads as finished: its pull requests land as a count instead.
  const links = row.subject.links;
  const landed = links.filter((l) => l.state === "merged").length;
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <span className="inline-flex min-w-0 items-center gap-1.5">
            {row.subject.closed === null && state.progress >= 1 ? (
              <span className="text-xs text-muted-foreground tabular-nums">
                {links.length === 0 ? "waits" : `${landed}/${links.length} PRs merged`}
              </span>
            ) : (
              <ProgressBar
                confidence={state.confidence.value}
                progress={state.progress}
                tone={row.held ? "held" : watcher.stale ? "warn" : "ok"}
              />
            )}
            {watcher.stale ? (
              <TriangleAlertIcon
                aria-label="Watcher behind or failing"
                className="size-3.5 text-warn"
              />
            ) : null}
          </span>
        }
      />
      <TooltipContent>
        <span className="flex max-w-xs flex-col gap-0.5">
          {row.held ? (
            <span>Last state, {heldMark(row.subject, now)}</span>
          ) : watcher.last_ok === null ? null : (
            <span>Updated {agoPast(watcher.last_ok, now)}</span>
          )}
          <span>{progressText(state.progress, state.confidence.value)}</span>
          {state.confidence.reason === "" ? null : <span>{state.confidence.reason}</span>}
          {watcher.error === null ? null : <span>Last error: {watcher.error}</span>}
        </span>
      </TooltipContent>
    </Tooltip>
  );
}

/**
 * The CI bars of an open ticket whose checks run or failed, each link's branch CI first, then its trunk CI (main CI on
 * its merge commit, the queue build of its candidate): their progress goes under the chip. A link closed without
 * merging (`linkEndedUnmerged`) draws none: its checks never count.
 */
function ciBars(row: PanelRow) {
  if (!isOpen(row.subject)) {
    return [];
  }
  return row.subject.links.flatMap((link) => {
    if (linkEndedUnmerged(link)) {
      return [];
    }
    const title = linkDetail(link).title;
    const branch =
      ciRunning(link.checks) || ciFailed(link.checks)
        ? [{ checks: link.checks, key: `${link.link}`, kind: "branch" as const, title }]
        : [];
    const trunk = link.trunk
      .filter((ci) => ciRunning(ci.checks) || ciFailed(ci.checks))
      .map((ci) => ({ checks: ci.checks, key: `${link.link}-${ci.kind}`, kind: ci.kind, title }));
    return [...branch, ...trunk];
  });
}

/**
 * The Status cell: a pending ask first (`AskChip`, a chip that opens it) and the watcher's behind-or-failing mark when
 * the Progress column that carries it is hidden (`staleMark`); then the status chip (`taskStatusOf`, overlordd's facts
 * only), under it what ends its wait, then the CI progress of each pull request's branch, main CI or queue build that
 * runs or failed.
 */
function StatusCell({
  row,
  ticketLink,
  staleMark,
  vocab,
  waits,
}: {
  readonly row: PanelRow;
  readonly ticketLink: (slug: string) => InAppLink;
  readonly staleMark: boolean;
  readonly vocab: Vocab;
  readonly waits: WaitContext;
}) {
  const status = taskStatusOf(row, waits);
  const stale = staleMark && row.subject.watcher?.stale === true;
  return (
    <span className="flex min-w-0 flex-col items-start gap-1">
      {row.asks.length === 0 && !stale ? null : (
        <span className="inline-flex max-w-full min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1">
          <AskChip row={row} />
          {stale ? (
            <TriangleAlertIcon
              aria-label="Watcher behind or failing"
              className="size-3.5 text-warn"
            />
          ) : null}
        </span>
      )}
      <TaskStatusChip status={status} vocab={vocab} />
      {status.condition === null ? null : (
        <TaskConditionLine condition={status.condition} ticketLink={ticketLink} />
      )}
      <BlockedByChain chain={row.subject.blocked_by} />
      {ciBars(row).map((bar) => (
        <CiProgress checks={bar.checks} compact key={bar.key} kind={bar.kind} reason={bar.title} />
      ))}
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
      {row.subject.closed ? <span className="max-sm:hidden">closed </span> : null}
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
  projectTitles,
  waits,
}: PanelColumnsOpts): Col<PanelRow>[] {
  const bandRank = (v: unknown) => BANDS.findIndex((b) => b === v);
  const statusRank = (v: unknown) => {
    const key = taskStatusKey(v);
    return key === null ? TASK_STATUSES.length : TASK_STATUSES.indexOf(key);
  };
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
        label: "Open or closed",
        valueLabel: (v) => bandWord(BANDS[bandRank(v)] ?? "open", vocab),
      },
      sortFn: (a, b, id) => bandRank(a.getValue(id)) - bandRank(b.getValue(id)),
    },
    {
      accessorFn: (r) => r.order,
      id: "order",
      meta: { groupOnly: true, label: "Order" },
      sortFn: "basic",
    },
    {
      accessorFn: (r) => r.subject.id ?? "",
      cell: ({ getValue }) => {
        const id = String(getValue());
        return id === "" ? null : <CopyText label="id" text={id} />;
      },
      id: "id",
      maxSize: COL.ID_CEILING_SHORT,
      meta: { from: "sm", label: "ID", search: true },
      minSize: COL.ID_FLOOR,
      size: COL.ID,
      sortFn: "alphanumeric",
    },
    {
      accessorFn: (r) => r.subject.title,
      cell: ({ row }) => (
        <TitleCell now={now} projectTitles={projectTitles} row={row.original} vocab={vocab} />
      ),
      enableHiding: false,
      id: "name",
      meta: {
        label: word(vocab, "ticket", { sentence: true }),
        primary: true,
        search: true,
        sortWords: ["A to Z", "Z to A"],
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
        label: "Activity",
        valueLabel: (v) => {
          const key = ACTIVITIES.find((a) => a === v);
          return key === undefined ? (v === "" ? "closed" : v) : activityWord(key, vocab);
        },
      },
      sortFn: (a, b, id) => activityRank(a.getValue(id)) - activityRank(b.getValue(id)),
      sortUndefined: "last",
    },
    {
      // The status key (`taskStatusKeyOf`), the filter's values; sorted in `TASK_STATUSES`' order, what needs the eye
      // first.
      accessorFn: (r) => taskStatusKeyOf(r),
      cell: ({ row }) => (
        <StatusCell
          row={row.original}
          staleMark={!progress}
          ticketLink={ticketLink}
          vocab={vocab}
          waits={waits}
        />
      ),
      filterFn: oneOf,
      id: "status",
      meta: {
        aside: true,
        className: "align-top pt-2.5",
        filter: true,
        headerSortOnly: true,
        label: "Status",
        valueLabel: (v) => {
          const key = taskStatusKey(v);
          return key === null ? String(v) : taskStatusWord(key, vocab);
        },
      },
      minSize: COL.WORD,
      size: COL.STATUS,
      sortFn: (a, b, id) => statusRank(a.getValue(id)) - statusRank(b.getValue(id)),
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
              label: "Progress",
              sortWords: ["least done first", "most done first"],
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
      meta: { groupOnly: true, label: "Summary", search: true },
    },
    {
      // Drawn as the Status chip and its condition; searched, never a column.
      accessorFn: (r) => {
        const status = taskStatusOf(r, waits);
        return [
          taskStatusWord(status.key, vocab),
          status.condition?.text ?? "",
          status.detail ?? "",
        ]
          .join(" ")
          .trim();
      },
      id: "waiting",
      meta: { groupOnly: true, label: "Waiting on", search: true },
    },
    {
      accessorFn: (r) => r.subject.slug,
      id: "slug",
      meta: { groupOnly: true, label: "Slug", search: true },
    },
    {
      // Every pull request of the ticket, in any repository, as overlordd reads them (`Subject.links`), never from an
      // agent's text.
      accessorFn: (r) => linksSortValue(r.subject.links),
      cell: ({ row }) => <LinksCell links={row.original.subject.links} />,
      id: "pr",
      meta: { from: "lg", label: "PR" },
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
      meta: { filter: true, from: "lg", label: "Merge train" },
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
        foldLabel: (r: PanelRow) => (r.subject.closed ? "closed" : "age"),
        from: "sm",
        label: "Age",
        sortWords: ["newest first", "oldest first"],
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
      meta: { className: "px-1 text-right max-sm:w-14", label: "Actions", quiet: true },
      size: COL.NARROW,
    },
  ];
}
