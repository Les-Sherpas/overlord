import type { ModelOverrideView, ProcessEntry } from "@overlord/api/client/types.gen";
import {
  fallbackWhy,
  isState,
  LOAD_WORD,
  LOADS,
  loadIsEstimate,
  loadWhy,
  STATE_LABELS,
  STATES,
  stateOf,
} from "@overlord/core/processes/rows";
import { spanShort } from "@overlord/core/time";
import { Badge, BRACKET_TAG } from "@/components/atoms/Badge";
import { CopyText } from "@/components/atoms/CopyText";
import { Tip } from "@/components/atoms/Tooltip";
import { COL } from "@/features/table/columnScale";
import { type Col, oneOf } from "@/features/table/features";
import type { InAppLink } from "@/lib/links";
import { RowActions } from "./RowActions";

const LOAD_VARIANT = {
  heavy: "warn",
  light: "secondary",
  medium: "info",
  none: "secondary",
} as const;

/**
 * A row's place: its queue number, or what it is (Service, Uncounted, Running) unless `said`, grouped by state, where
 * the group row already says so.
 */
function PlaceCell({ entry, said }: { readonly entry: ProcessEntry; readonly said: boolean }) {
  if (entry.service) {
    return said ? null : (
      <Badge className={BRACKET_TAG} variant="info">
        Service
      </Badge>
    );
  }
  if (entry.untrackedBy !== null) {
    return said ? null : (
      <Badge className={BRACKET_TAG} variant="outline">
        Uncounted
      </Badge>
    );
  }
  if (entry.running) {
    return said ? null : (
      <Badge className={BRACKET_TAG} variant="ok">
        Running
      </Badge>
    );
  }
  return <span className="text-xs text-muted-foreground tabular-nums">#{entry.position}</span>;
}

/** Who asked: the session (with its workspace when another's), its fallback model if any, and on a phone the command. */
function WhoCell({
  entry,
  fallback,
  project,
}: {
  readonly entry: ProcessEntry;
  readonly fallback: ModelOverrideView | undefined;
  readonly project: string;
}) {
  let who = <span className="text-muted-foreground">Unknown</span>;
  if (entry.session !== null && entry.workspace === project) {
    who = <span className="max-w-full truncate font-medium">{entry.session}</span>;
  } else if (entry.session !== null) {
    who = (
      <span className="max-w-full truncate">
        <span className="font-medium">{entry.session}</span>{" "}
        <span className="font-mono text-xs text-muted-foreground">{entry.workspace}</span>
      </span>
    );
  }
  return (
    <span className="flex min-w-0 flex-col items-start gap-0.5">
      {who}
      {/* A phone wraps it whole (two lines from 360px, three at 320); a desk keeps it to one, the rest on hover. */}
      {fallback === undefined ? null : (
        <Tip text={fallbackWhy(fallback)}>
          <span className="max-w-full text-2xs [overflow-wrap:anywhere] text-warn sm:line-clamp-1">
            on fallback <span className="font-mono">{fallback.model}</span>: {fallback.reason}
          </span>
        </Tip>
      )}
      <span className="line-clamp-2 max-w-full font-mono text-xs break-all text-muted-foreground sm:hidden">
        {entry.command}
      </span>
      {loadIsEstimate(entry) ? (
        <span className="text-2xs text-muted-foreground md:hidden">estimate</span>
      ) : null}
    </span>
  );
}

/** A row's load in the pool, said as an estimate when it is one; a service is exempt. */
function LoadCell({ entry }: { readonly entry: ProcessEntry }) {
  if (entry.service) {
    return (
      <Badge
        className={BRACKET_TAG}
        title="A long-lived process, exempt from the pool"
        variant="secondary"
      >
        Service
      </Badge>
    );
  }
  return (
    <span className="inline-flex items-baseline gap-1.5">
      <Badge className={BRACKET_TAG} title={loadWhy(entry)} variant={LOAD_VARIANT[entry.load]}>
        {LOAD_WORD[entry.load]}
      </Badge>
      {loadIsEstimate(entry) ? (
        <Tip text={loadWhy(entry)}>
          <span className="text-2xs text-muted-foreground">estimate</span>
        </Tip>
      ) : null}
    </span>
  );
}

/**
 * The Processes table's columns: state (grouping only), place, who asked, the command, the ticket, the load, how long,
 * and a cancel. `project` is the page's workspace: a session of another one is named, never linked (its chat lives under
 * its own workspace); one of this workspace is the row's link (the page's `rowLink`), so its name is plain text here. On
 * a phone the place and how long fold under who asked, each said with its word ("queue #2", "waiting 1m").
 */
export function processColumns(
  now: number,
  project: string,
  actions: {
    readonly cancel: (entry: ProcessEntry) => void;
    /** Where a row's chat is: the session's, when it is this workspace's. */
    readonly chatOf: (entry: ProcessEntry) => InAppLink | null;
    /** Where a row's ticket opens: its panel on the Tasks page, when it is this workspace's. */
    readonly taskOf: (entry: ProcessEntry) => InAppLink | null;
    readonly force: (entry: ProcessEntry) => void;
    readonly untrack: (entry: ProcessEntry) => void;
    /** The sessions on the provider fallback right now, by name: a row says so under the one that asked. */
    readonly fallbacks: ReadonlyMap<string, ModelOverrideView>;
  },
): Col<ProcessEntry>[] {
  return [
    {
      accessorFn: stateOf,
      id: "state",
      meta: {
        groupOnly: true,
        label: "State",
        valueLabel: (v) => (isState(v) ? STATE_LABELS[v] : v),
      },
      sortFn: (a, b) => STATES.indexOf(stateOf(a.original)) - STATES.indexOf(stateOf(b.original)),
    },
    {
      accessorFn: (r) => r.position,
      cell: ({ row, table }) => (
        <PlaceCell entry={row.original} said={table.getColumn("state")?.getIsGrouped() === true} />
      ),
      id: "place",
      meta: {
        aside: true,
        foldLabel: (r: ProcessEntry) =>
          r.running || r.service || r.untrackedBy !== null ? "" : "queue",
        label: "Queue order",
        sortWords: ["next first", "last first"],
      },
      size: COL.WORD,
      sortFn: "basic",
    },
    {
      accessorFn: (r) => r.session ?? "",
      cell: ({ row }) => (
        <WhoCell
          entry={row.original}
          fallback={
            row.original.session === null ? undefined : actions.fallbacks.get(row.original.session)
          }
          project={project}
        />
      ),
      filterFn: oneOf,
      id: "who",
      meta: {
        filter: true,
        label: "Asked by",
        primary: true,
        search: true,
        sortWords: ["A to Z", "Z to A"],
      },
      size: COL.NAME,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.command,
      cell: ({ row }) => (
        <Tip text={`${row.original.command}\nin ${row.original.cwd}`}>
          <span className="block truncate font-mono text-xs">{row.original.command}</span>
        </Tip>
      ),
      id: "command",
      meta: { from: "sm", headerSortOnly: true, label: "Command", search: true },
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.ticket?.title ?? "",
      cell: ({ row }) => {
        const r = row.original;
        return r.ticket === null ? (
          <span className="text-subtle-foreground">—</span>
        ) : (
          <span className="flex min-w-0 items-baseline gap-2">
            {r.ticket.id === null ? null : <CopyText label="id" text={r.ticket.id} />}
            <span className="truncate">{r.ticket.title}</span>
          </span>
        );
      },
      id: "ticket",
      meta: { from: "lg", headerSortOnly: true, label: "Ticket", search: true },
      size: COL.TICKET,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.load,
      cell: ({ row }) => <LoadCell entry={row.original} />,
      filterFn: oneOf,
      id: "load",
      size: COL.WORD,
      meta: {
        filter: true,
        from: "md",
        label: "Load",
        sortWords: ["lightest first", "heaviest first"],
        valueLabel: (v) => LOAD_WORD[LOADS.find((l) => l === v) ?? "medium"],
      },
      sortFn: (a, b, id) =>
        LOADS.findIndex((l) => l === a.getValue(id)) - LOADS.findIndex((l) => l === b.getValue(id)),
    },
    {
      accessorFn: (r) => Math.max(0, now - r.since),
      cell: ({ getValue }) => {
        const value = getValue();
        return (
          <span className="text-xs text-muted-foreground tabular-nums">
            {typeof value === "number" ? spanShort(value) : ""}
          </span>
        );
      },
      id: "since",
      meta: {
        aside: true,
        className: "text-right",
        // Since admitted while it runs, since queued while it waits: a phone's second line says which.
        foldLabel: (r: ProcessEntry) =>
          !r.running && !r.service && r.untrackedBy === null ? "waiting" : "up",
        label: "Time",
        sortWords: ["shortest first", "longest first"],
      },
      size: COL.NARROW,
      sortFn: "basic",
    },
    {
      cell: ({ row }) => (
        <RowActions
          actions={actions}
          chat={actions.chatOf(row.original)}
          entry={row.original}
          task={actions.taskOf(row.original)}
          fallback={
            row.original.session === null ? undefined : actions.fallbacks.get(row.original.session)
          }
        />
      ),
      enableHiding: false,
      enableResizing: false,
      enableSorting: false,
      id: "actions",
      meta: { className: "px-1 text-right max-sm:w-14", label: "Actions", quiet: true },
      size: COL.NAME,
    },
  ];
}
