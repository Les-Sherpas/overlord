import {
  MESSAGE_STATE_LABELS,
  type MessageRow,
  type MessageState,
} from "@overlord/core/messages/rows";
import { sourceLabel } from "@overlord/core/sources";
import { agoOrDay, msOf } from "@overlord/core/time";
import { cn } from "cn";
import { ExternalLinkIcon } from "lucide-react";
import { SourceMark } from "@/components/SourceMark";
import { Badge, BRACKET_TAG } from "@/components/ui/badge";
import { type Col, oneOf } from "@/features/table/features";

/** A day or more waiting turns a to-answer message's age to the warn tone. */
const LONG_WAIT_MS = 86_400_000;

/**
 * The Messages table's columns: the state (grouping and filter), the channel's mark, the message (sender and thread,
 * its excerpt under it, a link to it on its service), its age from when it was sent (oldest first by default).
 */
export function messageColumns({ now }: { readonly now: number }): Col<MessageRow>[] {
  return [
    {
      accessorFn: (r) => r.state,
      filterFn: oneOf,
      id: "state",
      meta: {
        filter: true,
        groupOnly: true,
        label: "State",
        valueLabel: (v) => MESSAGE_STATE_LABELS[v as MessageState] ?? v,
      },
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.channel,
      cell: ({ row }) => <SourceMark channel={row.original.channel} />,
      enableSorting: false,
      filterFn: oneOf,
      id: "source",
      meta: { aside: true, filter: true, label: "Source", valueLabel: sourceLabel },
      size: 56,
    },
    {
      accessorFn: (r) => `${r.sender ?? ""} ${r.chat ?? ""} ${r.title} ${r.excerpt}`,
      cell: ({ row }) => {
        const r = row.original;
        const where = [r.sender, r.chat].filter((p) => p !== null && p !== "").join(" · ");
        return (
          <span className="flex min-w-0 flex-col gap-0.5">
            <span className="flex min-w-0 items-center gap-2">
              {r.unseen ? (
                <span
                  aria-hidden="true"
                  className="size-1.5 shrink-0 rounded-[1px] bg-primary"
                  title="Not seen yet"
                />
              ) : null}
              <span className="min-w-0 truncate font-medium">{r.title}</span>
              {r.link === null ? null : (
                <a
                  aria-label={`Open “${r.title}” in ${sourceLabel(r.channel)}`}
                  className="shrink-0 text-muted-foreground hover:text-foreground"
                  href={r.link}
                  rel="noreferrer"
                  target="_blank"
                  title={`Open in ${sourceLabel(r.channel)}`}
                >
                  <ExternalLinkIcon aria-hidden="true" className="size-3.5" />
                </a>
              )}
            </span>
            {where === "" ? null : (
              <span className="truncate text-xs text-foreground/80">{where}</span>
            )}
            <span
              aria-hidden={r.excerpt === "" ? "true" : undefined}
              className="truncate text-xs text-muted-foreground"
            >
              {r.excerpt === "" ? "\u00a0" : r.excerpt}
            </span>
          </span>
        );
      },
      enableHiding: false,
      id: "message",
      meta: { label: "Message", primary: true, search: true },
      minSize: 240,
      size: 480,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.state,
      cell: ({ row }) => {
        const s = row.original.state;
        return (
          <Badge className={BRACKET_TAG} variant={s === "answer" ? "info" : "outline"}>
            {MESSAGE_STATE_LABELS[s]}
          </Badge>
        );
      },
      enableSorting: false,
      id: "status",
      meta: { aside: true, from: "md", label: "State" },
      size: 120,
    },
    {
      accessorFn: (r) => Math.max(0, now - msOf(r.sentTs)),
      cell: ({ row }) => {
        const r = row.original;
        const long = r.state === "answer" && now - msOf(r.sentTs) >= LONG_WAIT_MS;
        return (
          <span
            className={cn("text-xs tabular-nums", long ? "text-warn" : "text-muted-foreground")}
            title={new Date(msOf(r.sentTs)).toLocaleString()}
          >
            {agoOrDay(msOf(r.sentTs), now)}
          </span>
        );
      },
      id: "age",
      meta: { aside: true, className: "text-right", label: "Age" },
      size: 112,
      sortFn: "basic",
    },
  ];
}
