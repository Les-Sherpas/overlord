import type { ModelOverrideView, ProcessEntry } from "@overlord/api/client/types.gen";
import {
  isState,
  LOAD_WORD,
  LOADS,
  loadWhy,
  STATE_LABELS,
  STATES,
  stateOf,
} from "@overlord/core/processes/rows";
import { spanShort } from "@overlord/core/time";
import { CopyText } from "@/components/CopyText";
import { Badge, BRACKET_TAG } from "@/components/ui/badge";
import { type Col, oneOf } from "@/features/table/features";
import { RowActions } from "./RowActions";

const LOAD_VARIANT = {
  heavy: "warn",
  light: "secondary",
  medium: "info",
  none: "secondary",
} as const;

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
      cell: ({ row, table }) => {
        const r = row.original;
        // Grouped by state, the group row already says Running, Services or Untracked: only a queue place is drawn.
        const said = table.getColumn("state")?.getIsGrouped() === true;
        if (r.service) {
          return said ? null : (
            <Badge className={BRACKET_TAG} variant="info">
              Service
            </Badge>
          );
        }
        if (r.untrackedBy !== null) {
          return said ? null : (
            <Badge className={BRACKET_TAG} variant="outline">
              Untracked
            </Badge>
          );
        }
        if (r.running) {
          return said ? null : (
            <Badge className={BRACKET_TAG} variant="ok">
              Running
            </Badge>
          );
        }
        return <span className="text-xs text-muted-foreground tabular-nums">#{r.position}</span>;
      },
      id: "place",
      meta: {
        aside: true,
        foldLabel: (r: ProcessEntry) =>
          r.running || r.service || r.untrackedBy !== null ? "" : "queue",
        label: "Place",
      },
      size: 96,
      sortFn: "basic",
    },
    {
      accessorFn: (r) => r.session ?? "",
      cell: ({ row }) => {
        const r = row.original;
        let who = <span className="text-muted-foreground">Unknown</span>;
        if (r.session !== null && r.workspace === project) {
          who = <span className="max-w-full truncate font-medium">{r.session}</span>;
        } else if (r.session !== null) {
          who = (
            <span className="max-w-full truncate">
              <span className="font-medium">{r.session}</span>{" "}
              <span className="font-mono text-xs text-muted-foreground">{r.workspace}</span>
            </span>
          );
        }
        const fallback = r.session === null ? undefined : actions.fallbacks.get(r.session);
        return (
          <span className="flex min-w-0 flex-col items-start gap-0.5">
            {who}
            {fallback === undefined ? null : (
              <span
                className="max-w-full truncate text-2xs text-warn"
                title={`${fallback.reason}. Its own model ${fallback.back} is untouched, and it goes back when that ends.`}
              >
                on fallback <span className="font-mono">{fallback.model}</span>
                {fallback.slug === null ? " for its turn" : ` for ${fallback.slug}`}
              </span>
            )}
            <span className="line-clamp-2 max-w-full font-mono text-xs break-all text-muted-foreground sm:hidden">
              {r.command}
            </span>
          </span>
        );
      },
      filterFn: oneOf,
      id: "who",
      meta: { filter: true, label: "Asked by", primary: true, search: true },
      size: 176,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.command,
      cell: ({ row }) => (
        <span
          className="block truncate font-mono text-xs"
          title={`${row.original.command}\nin ${row.original.cwd}`}
        >
          {row.original.command}
        </span>
      ),
      id: "command",
      meta: { from: "sm", label: "Command", search: true },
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
      meta: { from: "lg", label: "Ticket", search: true },
      size: 288,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.load,
      cell: ({ row }) => {
        const r = row.original;
        if (r.service) {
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
          <Badge className={BRACKET_TAG} title={loadWhy(r)} variant={LOAD_VARIANT[r.load]}>
            {LOAD_WORD[r.load]}
          </Badge>
        );
      },
      filterFn: oneOf,
      id: "load",
      size: 96,
      meta: {
        filter: true,
        from: "md",
        label: "Load",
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
        label: "For",
      },
      size: 64,
      sortFn: "basic",
    },
    {
      cell: ({ row }) => (
        <RowActions
          actions={actions}
          entry={row.original}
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
      size: 176,
    },
  ];
}
