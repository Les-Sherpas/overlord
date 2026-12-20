import { formatRun, SCHEDULE_ZONE } from "@overlord/core/schedules/cron";
import type { LastRun, ScheduleKind, ScheduleTableRow } from "@overlord/core/schedules/rows";
import { ago } from "@overlord/core/time";
import { cn } from "cn";
import { Tip } from "@/components/atoms/Tooltip";
import { COL } from "@/features/table/columnScale";
import { type Col, oneOf } from "@/features/table/features";
import { followInApp, type InAppLink } from "@/lib/links";
import { Runs } from "./Runs";
import { ScheduleMenu } from "./ScheduleMenu";
import { ScheduleStateTag, stateWord } from "./ScheduleStateTag";

const KINDS: readonly ScheduleKind[] = ["user", "system"];

/**
 * The table widths (px) each optional column needs besides the ones before it, in the order they leave as the table
 * narrows (beside an open panel it is narrower than the window): Name, Runs, State and the menu always keep their
 * floors, then Last run, Next and Does join, so Name is never squeezed under `COL.TITLE_FLOOR`.
 */
const ROOM_LAST = COL.TITLE_FLOOR + COL.TEXT_FLOOR + COL.BADGE + COL.MENU + COL.TIME;
const ROOM_NEXT = ROOM_LAST + COL.COMPACT;
const ROOM_DOES = ROOM_NEXT + COL.NAME;

/** A group row's name for whose rows it holds. */
export function kindLabel(kind: string): string {
  return kind === "user" ? "Yours" : "System";
}

/** What a row runs: a user schedule's role, repository and model, a system row's queued action. */
function Does({ row }: { readonly row: ScheduleTableRow }) {
  if (row.kind === "system") {
    return (
      <span className="font-mono text-muted-foreground text-xs">queues {row.cron.action}</span>
    );
  }
  const { profile, model, repo } = row.schedule;
  return (
    <span className="flex min-w-0 items-baseline gap-2">
      <span className="shrink-0">{profile}</span>
      {repo === null ? null : (
        <Tip text={repo}>
          <span className="shrink-0 font-mono text-xs">
            {/* The clone by its directory name; the full path is the title's and the panel's. */}
            {repo.split("/").findLast((part) => part !== "") ?? repo}
          </span>
        </Tip>
      )}
      {model === null ? null : (
        <span className="min-w-0 truncate font-mono text-muted-foreground text-xs">{model}</span>
      )}
    </span>
  );
}

/**
 * How and when the last run ended: a dispatched run names its ticket as a primary link (out of the tab order: the row
 * keeps one control, and the panel's history reaches it by keyboard), a failed one reads in the danger tone.
 */
function LastRunCell({
  last,
  now,
  ticketLink,
}: {
  readonly last: LastRun | null;
  readonly now: number;
  readonly ticketLink: (slug: string) => InAppLink;
}) {
  if (last === null) {
    return <span className="text-subtle-foreground">—</span>;
  }
  const when = ago(last.at, now);
  if (last.ticket !== null && !last.failed) {
    const link = ticketLink(last.ticket);
    return (
      <span className="min-w-0">
        <a
          className="min-w-0 font-mono text-primary text-xs underline-offset-2 [overflow-wrap:anywhere] hover:underline"
          href={link.href}
          onClick={(event) => followInApp(event, link.follow)}
          tabIndex={-1}
        >
          {last.ticket}
        </a>{" "}
        <span className="whitespace-nowrap text-muted-foreground text-xs tabular-nums">{when}</span>
      </span>
    );
  }
  return (
    <span
      className={cn("tabular-nums", last.failed ? "text-destructive" : "text-muted-foreground")}
    >
      {last.status} {when}
    </span>
  );
}

/**
 * The Schedules table's columns: whose it is (the grouping), its name (a user schedule's title, a system row's name in
 * mono), when it runs in words, what it does, its state tag, when it fires next and how its last run ended, then a
 * user schedule's menu. On a phone Runs, State, Next and Last run read on a line under the name.
 */
export function scheduleColumns({
  now,
  ticketLink,
  onEdit,
}: {
  readonly now: number;
  /** A ticket's panel on the Tasks page, by slug. */
  readonly ticketLink: (slug: string) => InAppLink;
  /** Opens a user schedule's panel in its edit form, by name. */
  readonly onEdit: (name: string) => void;
}): Col<ScheduleTableRow>[] {
  const kindRank = (v: unknown) => KINDS.findIndex((k) => k === v);
  return [
    {
      accessorFn: (r) => r.kind,
      id: "kind",
      meta: { groupLabel: kindLabel, groupOnly: true, label: "Kind", valueLabel: kindLabel },
      sortFn: (a, b, id) => kindRank(a.getValue(id)) - kindRank(b.getValue(id)),
    },
    {
      accessorFn: (r) => r.label,
      cell: ({ row }) =>
        row.original.kind === "user" ? (
          <span className="[overflow-wrap:break-word]">{row.original.label}</span>
        ) : (
          <span className="font-mono text-xs [overflow-wrap:anywhere]">{row.original.label}</span>
        ),
      enableHiding: false,
      id: "name",
      meta: { label: "Name", primary: true, search: true },
      minSize: COL.TITLE_FLOOR,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.words ?? r.expression,
      cell: ({ row }) => <Runs expression={row.original.expression} />,
      id: "runs",
      meta: { aside: true, label: "Runs", search: true },
      minSize: COL.TEXT_FLOOR,
      size: COL.STATUS,
      sortFn: "text",
    },
    {
      accessorFn: (r) => (r.kind === "user" ? r.schedule.profile : `queues ${r.cron.action}`),
      cell: ({ row }) => <Does row={row.original} />,
      id: "does",
      meta: { from: "lg", fromRoom: ROOM_DOES, label: "Does" },
      minSize: COL.NAME,
      size: COL.STATUS,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.state,
      cell: ({ row }) => <ScheduleStateTag state={row.original.state} />,
      filterFn: oneOf,
      id: "state",
      meta: { aside: true, filter: true, label: "State", valueLabel: stateWord },
      // Wide enough for `[to enable]` and for its header's label, sort arrow and filter button.
      minSize: COL.BADGE,
      size: COL.BADGE,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.next ?? undefined,
      cell: ({ getValue }) => {
        const at = getValue();
        return typeof at === "number" ? (
          <Tip text={`${formatRun(at, now)}, ${SCHEDULE_ZONE}`}>
            <span className="whitespace-nowrap text-muted-foreground text-xs tabular-nums">
              {ago(at, now)}
            </span>
          </Tip>
        ) : (
          <span className="text-subtle-foreground">—</span>
        );
      },
      id: "next",
      meta: { aside: true, foldLabel: "next", fromRoom: ROOM_NEXT, label: "Next" },
      minSize: COL.COMPACT,
      size: COL.TIME,
      sortFn: "basic",
      sortUndefined: "last",
    },
    {
      accessorFn: (r) => r.last?.status ?? "",
      cell: ({ row }) => <LastRunCell last={row.original.last} now={now} ticketLink={ticketLink} />,
      filterFn: oneOf,
      id: "last",
      meta: {
        aside: true,
        filter: true,
        foldLabel: "last run",
        fromRoom: ROOM_LAST,
        label: "Last run",
        valueLabel: (v) => (v === "" ? "never run" : v),
      },
      minSize: COL.TIME,
      size: COL.STATUS,
      sortFn: "text",
    },
    {
      cell: ({ row }) =>
        row.original.kind === "user" ? (
          <ScheduleMenu
            onEdit={() => onEdit(row.original.kind === "user" ? row.original.schedule.name : "")}
            schedule={row.original.schedule}
          />
        ) : null,
      enableHiding: false,
      enableResizing: false,
      enableSorting: false,
      id: "actions",
      meta: { className: "py-1 pr-2 pl-1 text-right max-sm:w-14", label: "Actions", quiet: true },
      size: COL.MENU,
    },
  ];
}
