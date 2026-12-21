import type { AskJson } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { ACTIVITIES, activityWord } from "@overlord/core/sessions/activity";
import { linksSortValue } from "@overlord/core/sessions/links";
import type { PanelRow } from "@overlord/core/sessions/rows";
import {
  TASK_STATUSES,
  taskStatusKey,
  taskStatusKeyOf,
  taskStatusOf,
  taskStatusWord,
} from "@overlord/core/sessions/taskStatus";
import type { WaitContext } from "@overlord/core/sessions/waitSentence";
import { instant, spanShort } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { CopyText } from "@/components/atoms/CopyText";
import { COL } from "@/features/table/columnScale";
import { type Col, oneOf } from "@/features/table/features";
import type { InAppLink } from "@/lib/links";
import { LinksCell } from "./LinksCell";
import { TaskCell, TaskChecksLine, TaskStateLine } from "./TaskCell";
import { TaskMenu } from "./TaskMenu";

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
  /** Whether the `panel.section.progress` flag is on: off leaves the meter off the state line and progress off the sort. */
  readonly progress: boolean;
  /** Each project's title by key (`PanelRead.projects`): the chip a ticket in one shows. */
  readonly projectTitles: ReadonlyMap<string, string>;
};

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
 * it), the task as one wide state-first cell (`TaskCell`: its state line, the row's link around its title and summary,
 * its checks line), its session's activity, its status and its progress as filters and sorts (never drawn as columns:
 * the cell says them), the pull request and its age (`aside`: under the title on a phone), and its menu. No column names
 * the session that runs it. Progress sorts only while the `panel.section.progress` flag is on (`opts.progress`), which
 * also draws the meter.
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
        <TaskCell now={now} projectTitles={projectTitles} row={row.original} vocab={vocab} />
      ),
      enableHiding: false,
      id: "name",
      meta: {
        // From the top: its state line, then the title, line up with the PR and age cells' first line.
        className: "[td&]:align-top",
        label: word(vocab, "ticket", { sentence: true }),
        primary: true,
        primaryAbove: (r: PanelRow, grouped: readonly string[]) => (
          <TaskStateLine
            groupedByStatus={grouped.includes("status")}
            now={now}
            progress={progress}
            row={r}
            ticketLink={ticketLink}
            vocab={vocab}
            waits={waits}
          />
        ),
        primaryBelow: (r: PanelRow) => <TaskChecksLine row={r} />,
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
      // first. Drawn as the chip on the task cell's state line; filtered, grouped and sorted, never a column.
      accessorFn: (r) => taskStatusKeyOf(r),
      filterFn: oneOf,
      id: "status",
      meta: {
        filter: true,
        groupOnly: true,
        label: "Status",
        sortInView: true,
        sortWords: ["what needs the eye first", "what needs it last"],
        valueLabel: (v) => {
          const key = taskStatusKey(v);
          return key === null ? String(v) : taskStatusWord(key, vocab);
        },
      },
      sortFn: (a, b, id) => statusRank(a.getValue(id)) - statusRank(b.getValue(id)),
    },
    ...(progress
      ? [
          {
            // Drawn as the meter at the end of the task cell's state line; sorted, never a column.
            accessorFn: (r) => r.state?.progress,
            id: "progress",
            meta: {
              groupOnly: true,
              label: "Progress",
              sortInView: true,
              sortWords: ["least done first", "most done first"],
            },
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
      meta: { aside: true, className: "align-top pt-3", label: "PR" },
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
        className: "align-top pt-3 text-right",
        foldLabel: (r: PanelRow) => (r.subject.closed ? "closed" : "age"),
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
