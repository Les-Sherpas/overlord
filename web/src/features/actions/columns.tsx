import { type ActionRank, type ActionRow, RANK_LABELS } from "@overlord/core/actions/rows";
import { agoOrDay, msOf } from "@overlord/core/time";
import { cn } from "cn";
import {
  AlarmClockOffIcon,
  CheckIcon,
  ExternalLinkIcon,
  FileTextIcon,
  GitPullRequestIcon,
  LayoutPanelTopIcon,
  MessageCircleQuestionIcon,
  PinIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { COL } from "@/features/table/columnScale";
import { type Col, oneOf } from "@/features/table/features";

const SOURCE_LABELS: Readonly<Record<ActionRow["source"], string>> = {
  ask: "Session question",
  lavish: "Lavish decision",
  legacy: "a-toi.md",
  pin: "Keep in mind",
  pr: "Pull request",
};

const SOURCE_ICONS: Readonly<Record<ActionRow["source"], ReactNode>> = {
  ask: <MessageCircleQuestionIcon aria-hidden="true" className="size-4" />,
  lavish: <LayoutPanelTopIcon aria-hidden="true" className="size-4" />,
  legacy: <FileTextIcon aria-hidden="true" className="size-4" />,
  pin: <PinIcon aria-hidden="true" className="size-4" />,
  pr: <GitPullRequestIcon aria-hidden="true" className="size-4" />,
};

/** What a row's own actions do: open it in the panel (an ask's session, a Lavish page), end or snooze a pin. */
export type ActionHooks = {
  readonly openRow: (row: ActionRow) => void;
  readonly done: (row: ActionRow) => void;
  readonly snooze: (row: ActionRow) => void;
};

/** The deadline as written, in the warn tone once it is within three days or past. */
function Deadline({ row, now }: { readonly row: ActionRow; readonly now: number }) {
  if (row.deadline === null) {
    return <span className="text-subtle-foreground">—</span>;
  }
  const near = row.dueTs !== null && row.rank !== 4 && msOf(row.dueTs) - now <= 3 * 86_400_000;
  return (
    <span className={cn("text-xs", near ? "text-warn" : "text-muted-foreground")}>
      {row.deadline}
    </span>
  );
}

/**
 * The Actions table's columns: the rank (grouping only), the source's icon, what to do (a link to it outside, or a button
 * that opens it in the panel) with why it is the user's under it, the deadline, how long it has waited, and a pin's Done
 * and Snooze.
 */
export function actionColumns({
  now,
  hooks,
}: {
  readonly now: number;
  readonly hooks: ActionHooks;
}): Col<ActionRow>[] {
  return [
    {
      accessorFn: (r) => String(r.rank),
      id: "rank",
      meta: {
        groupOnly: true,
        label: "Criticality",
        valueLabel: (v) => RANK_LABELS[Number(v) as ActionRank] ?? v,
      },
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.source,
      cell: ({ row }) => (
        <span className="text-subtle-foreground" title={SOURCE_LABELS[row.original.source]}>
          {SOURCE_ICONS[row.original.source]}
          <span className="sr-only">{SOURCE_LABELS[row.original.source]}</span>
        </span>
      ),
      enableSorting: false,
      filterFn: oneOf,
      id: "source",
      meta: {
        aside: true,
        filter: true,
        label: "Source",
        valueLabel: (v) => SOURCE_LABELS[v as ActionRow["source"]] ?? v,
      },
      maxSize: COL.ID_CEILING_LONG,
      minSize: COL.ID_FLOOR,
      size: COL.ID,
    },
    {
      accessorFn: (r) => `${r.what} ${r.why}`,
      cell: ({ row }) => {
        const r = row.original;
        const inPanel = r.session !== null || r.artifact !== null;
        const title = (
          <span
            className={cn(
              "min-w-0 truncate",
              r.rank === 4 ? "text-muted-foreground line-through" : "font-medium",
            )}
          >
            {r.what}
          </span>
        );
        return (
          <span className="flex min-w-0 flex-col gap-0.5">
            {r.href !== null ? (
              <a
                className="flex min-w-0 items-center gap-1.5 hover:underline"
                href={r.href}
                rel="noreferrer"
                target="_blank"
              >
                {title}
                <ExternalLinkIcon
                  aria-hidden="true"
                  className="size-3.5 shrink-0 text-muted-foreground"
                />
              </a>
            ) : inPanel ? (
              <button
                className="flex min-w-0 text-left hover:underline"
                onClick={() => hooks.openRow(r)}
                type="button"
              >
                {title}
              </button>
            ) : (
              title
            )}
            <span className="truncate text-xs text-muted-foreground">{r.why}</span>
          </span>
        );
      },
      enableHiding: false,
      id: "what",
      meta: { label: "Action", primary: true, search: true },
      minSize: 240,
      size: 520,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.dueTs ?? Number.POSITIVE_INFINITY,
      cell: ({ row }) => <Deadline now={now} row={row.original} />,
      id: "deadline",
      meta: { aside: true, from: "md", label: "Deadline" },
      size: 140,
      sortFn: "basic",
    },
    {
      accessorFn: (r) => (r.sinceTs === null ? 0 : Math.max(0, now - msOf(r.sinceTs))),
      cell: ({ row }) => {
        const since = row.original.sinceTs;
        return since === null ? (
          <span className="text-subtle-foreground">—</span>
        ) : (
          <span className="text-xs text-muted-foreground tabular-nums">
            {agoOrDay(msOf(since), now)}
          </span>
        );
      },
      id: "waiting",
      meta: { aside: true, className: "text-right", label: "Waiting" },
      size: 112,
      sortFn: "basic",
    },
    {
      cell: ({ row }) => {
        const r = row.original;
        if (r.pin === null) {
          return null;
        }
        return (
          <span className="flex justify-end gap-0.5">
            <Button
              aria-label={`Snooze for a day: ${r.what}`}
              className="text-subtle-foreground"
              onClick={() => hooks.snooze(r)}
              size="icon-sm"
              title="Snooze for a day"
              variant="ghost"
            >
              <AlarmClockOffIcon aria-hidden="true" />
            </Button>
            <Button
              aria-label={`Mark done: ${r.what}`}
              className="text-subtle-foreground"
              onClick={() => hooks.done(r)}
              size="icon-sm"
              title="Mark done"
              variant="ghost"
            >
              <CheckIcon aria-hidden="true" />
            </Button>
          </span>
        );
      },
      enableHiding: false,
      enableResizing: false,
      enableSorting: false,
      id: "actions",
      meta: { className: "py-1 pr-2 pl-1 text-right", label: "Actions", quiet: true },
      size: 80,
    },
  ];
}
