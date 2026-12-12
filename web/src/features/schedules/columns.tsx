import type { CronRow } from "@overlord/core/schedules/rows";
import { ago } from "@overlord/core/time";
import { Badge, BRACKET_TAG } from "@/components/ui/badge";
import { type Col, oneOf } from "@/features/table/features";

/**
 * The Schedules table's columns: the cron row's name (the row's own text, mono), its schedule in words or as written,
 * whether it is on, when it fires next, and how and when its last run ended — in error's colour when it failed.
 */
export function cronColumns({ now }: { readonly now: number }): Col<CronRow>[] {
  return [
    {
      accessorFn: (r) => r.name,
      cell: ({ row }) => <span className="font-mono text-xs">{row.original.name}</span>,
      enableHiding: false,
      id: "name",
      meta: { label: "Name", primary: true, search: true },
      minSize: 160,
      size: 224,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.schedule,
      cell: ({ row }) => {
        const { schedule, words } = row.original;
        return words === null ? (
          <code className="text-xs text-muted-foreground">{schedule}</code>
        ) : (
          <span className="text-muted-foreground">{words}</span>
        );
      },
      id: "runs",
      // A phone loses the columns but not when a row runs: its schedule reads on the second line under the name.
      meta: { aside: true, label: "Runs" },
      sortFn: "text",
    },
    {
      accessorFn: (r) => (r.enabled ? "on" : "off"),
      cell: ({ row }) => (
        <Badge className={BRACKET_TAG} variant={row.original.enabled ? "ok" : "ghost"}>
          {row.original.enabled ? "on" : "off"}
        </Badge>
      ),
      filterFn: oneOf,
      id: "state",
      meta: {
        aside: true,
        filter: true,
        label: "State",
        valueLabel: (v) => (v === "on" ? "On" : "Off"),
      },
      // Wide enough for its header's label, sort arrow and filter button.
      size: 104,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.next ?? undefined,
      cell: ({ getValue }) => {
        const at = getValue();
        return (
          <span className="text-xs text-muted-foreground tabular-nums">
            {typeof at === "number" ? ago(at, now) : "—"}
          </span>
        );
      },
      id: "next",
      meta: { aside: true, foldLabel: "next", from: "sm", label: "Next" },
      sortFn: "basic",
      sortUndefined: "last",
    },
    {
      accessorFn: (r) => r.last,
      cell: ({ row }) => {
        const { last, lastRun } = row.original;
        if (last === "") {
          return <span className="text-subtle-foreground">—</span>;
        }
        return (
          <span
            className={`whitespace-nowrap ${
              last === "error" ? "text-destructive" : "text-muted-foreground"
            }`}
          >
            {last} {ago(lastRun, now)}
          </span>
        );
      },
      filterFn: oneOf,
      id: "last",
      meta: {
        aside: true,
        filter: true,
        foldLabel: "last run",
        label: "Last run",
        valueLabel: (v) => (v === "" ? "never run" : v),
      },
      sortFn: "text",
    },
  ];
}
