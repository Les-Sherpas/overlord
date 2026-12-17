import { describeSchedule, formatRun, SCHEDULE_ZONE } from "@overlord/core/schedules/cron";
import type {
  LastRun,
  ScheduleKind,
  ScheduleState,
  ScheduleTableRow,
} from "@overlord/core/schedules/rows";
import { ago } from "@overlord/core/time";
import { cn } from "cn";
import { Badge, BRACKET_TAG } from "@/components/ui/badge";
import { COL } from "@/features/table/columnScale";
import { type Col, oneOf } from "@/features/table/features";
import { followInApp, type InAppLink } from "@/lib/links";
import { ScheduleMenu } from "./actions";
import { scheduleColumnsText } from "./columns.i18n";

const KINDS: readonly ScheduleKind[] = ["user", "system"];

/** A group row's name for whose rows it holds. */
export function kindLabel(kind: string): string {
  return kind === "user" ? scheduleColumnsText("yours") : scheduleColumnsText("system");
}

/** A state as the row's tag says it. */
export function stateWord(state: string): string {
  switch (state) {
    case "to-enable":
      return scheduleColumnsText("stateToEnable");
    case "on":
      return scheduleColumnsText("stateOn");
    case "paused":
      return scheduleColumnsText("statePaused");
    default:
      return state;
  }
}

const STATE_TONES: Readonly<Record<ScheduleState, "ok" | "ghost" | "info">> = {
  on: "ok",
  paused: "ghost",
  "to-enable": "info",
};

/** A row's state as a bracketed tag: `[on]` ok, `[paused]` quiet, `[to enable]` info for an agent's proposal. */
export function StateTag({ state }: { readonly state: ScheduleState }) {
  return (
    <Badge className={BRACKET_TAG} variant={STATE_TONES[state]}>
      {stateWord(state)}
    </Badge>
  );
}

/** A cron expression in words, else as written in mono. */
export function Runs({ expression }: { readonly expression: string }) {
  const words = describeSchedule(expression);
  return words === null ? (
    <code className="font-mono text-muted-foreground text-xs">{expression}</code>
  ) : (
    <span className="text-muted-foreground">{words}</span>
  );
}

/** What a row runs: a user schedule's role and model, a system row's queued action. */
function Does({ row }: { readonly row: ScheduleTableRow }) {
  if (row.kind === "system") {
    return (
      <span className="font-mono text-muted-foreground text-xs">
        {scheduleColumnsText("queues", { action: row.cron.action })}
      </span>
    );
  }
  const { profile, model } = row.schedule;
  return (
    <span className="flex min-w-0 items-baseline gap-2">
      <span className="shrink-0">{profile}</span>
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
      meta: {
        groupLabel: kindLabel,
        groupOnly: true,
        label: scheduleColumnsText("kind"),
        valueLabel: kindLabel,
      },
      sortFn: (a, b, id) => kindRank(a.getValue(id)) - kindRank(b.getValue(id)),
    },
    {
      accessorFn: (r) => r.label,
      cell: ({ row }) =>
        row.original.kind === "user" ? (
          <span className="[overflow-wrap:anywhere]">{row.original.label}</span>
        ) : (
          <span className="font-mono text-xs [overflow-wrap:anywhere]">{row.original.label}</span>
        ),
      enableHiding: false,
      id: "name",
      meta: { label: scheduleColumnsText("name"), primary: true, search: true },
      minSize: COL.TITLE_FLOOR,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.words ?? r.expression,
      cell: ({ row }) => <Runs expression={row.original.expression} />,
      id: "runs",
      meta: { aside: true, label: scheduleColumnsText("runs"), search: true },
      minSize: COL.TEXT_FLOOR,
      size: COL.STATUS,
      sortFn: "text",
    },
    {
      accessorFn: (r) =>
        r.kind === "user"
          ? r.schedule.profile
          : scheduleColumnsText("queues", { action: r.cron.action }),
      cell: ({ row }) => <Does row={row.original} />,
      id: "does",
      meta: { from: "lg", label: scheduleColumnsText("does") },
      minSize: COL.NAME,
      size: COL.STATUS,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.state,
      cell: ({ row }) => <StateTag state={row.original.state} />,
      filterFn: oneOf,
      id: "state",
      meta: {
        aside: true,
        filter: true,
        label: scheduleColumnsText("state"),
        valueLabel: stateWord,
      },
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
          <span
            className="whitespace-nowrap text-muted-foreground text-xs tabular-nums"
            title={scheduleColumnsText("nextTitle", {
              run: formatRun(at, now),
              zone: SCHEDULE_ZONE,
            })}
          >
            {ago(at, now)}
          </span>
        ) : (
          <span className="text-subtle-foreground">—</span>
        );
      },
      id: "next",
      meta: {
        aside: true,
        foldLabel: scheduleColumnsText("nextFold"),
        label: scheduleColumnsText("next"),
      },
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
        foldLabel: scheduleColumnsText("lastRunFold"),
        label: scheduleColumnsText("lastRun"),
        valueLabel: (v) => (v === "" ? scheduleColumnsText("neverRun") : v),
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
      meta: {
        className: "py-1 pr-2 pl-1 text-right max-sm:w-14",
        label: scheduleColumnsText("actions"),
        quiet: true,
      },
      size: COL.MENU,
    },
  ];
}
