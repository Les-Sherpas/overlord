import type { Vocab } from "@overlord/api/vocab";
import {
  ARTIFACT_KINDS,
  type ArtifactEntry,
  type ArtifactKind,
  isArtifactKind,
  KIND_WORDS,
  ticketOf,
} from "@overlord/core/artifacts/entries";
import { ago, fullDateTime } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import {
  FileTextIcon,
  ImagesIcon,
  LayoutPanelTopIcon,
  type LucideIcon,
  NotebookTextIcon,
  WorkflowIcon,
} from "lucide-react";
import { Tip } from "@/components/atoms/Tooltip";
import { COL } from "@/features/table/columnScale";
import { type Col, oneOf } from "@/features/table/features";

/** Each kind's icon, heading its row's title. */
export const KIND_ICONS: Readonly<Record<ArtifactKind, LucideIcon>> = {
  diagram: WorkflowIcon,
  doc: FileTextIcon,
  images: ImagesIcon,
  lavish: LayoutPanelTopIcon,
  report: NotebookTextIcon,
};

/** A kind filter value's word; a value no kind has reads as itself. */
function kindLabel(value: unknown): string {
  const v = String(value);
  return isArtifactKind(v) ? KIND_WORDS[v].many : v;
}

/** Optional columns leave as the table narrows beside an open dock: Project first, then Session, then Ticket. */
const ROOM_TICKET = COL.TITLE_FLOOR + COL.BADGE + COL.TIME + COL.NAME;
const ROOM_SESSION = ROOM_TICKET + COL.NAME;
const ROOM_PROJECT = ROOM_SESSION + COL.NAME;

/** The line under a title: where a report came from, and a lavish artifact's life when it is not live any more. */
function Under({ entry }: { readonly entry: ArtifactEntry }) {
  const parts: string[] = [];
  if (entry.pr !== null) {
    parts.push(`${entry.pr.repo}#${entry.pr.number}`);
  }
  if (entry.kind === "images" && entry.files.length > 1) {
    parts.push(`${entry.files.length} pictures`);
  }
  if (entry.kind === "lavish" && entry.state !== "open") {
    parts.push(entry.state === "ended" ? "review ended" : "archived");
  }
  return parts.length === 0 ? null : (
    <span className="block truncate font-mono text-2xs text-muted-foreground">
      {parts.join(" · ")}
    </span>
  );
}

/**
 * The Artifacts table's columns: the title with its kind's icon (the primary cell), its kind, ticket, project and
 * session (each a filter), and when it was published, newest first. On a phone Kind, Ticket and the date read on a
 * line under the title.
 */
export function artifactColumns({
  now,
  projectTitle,
  vocab,
}: {
  readonly now: number;
  /** The workspace's words: the main session's own artifacts carry no ticket and say so in them. */
  readonly vocab: Vocab;
  /** A project key's title, as the Tasks page names projects. */
  readonly projectTitle: (key: string) => string;
}): Col<ArtifactEntry>[] {
  const kindRank = (v: unknown) => ARTIFACT_KINDS.findIndex((k) => k === v);
  const main = word(vocab, "main-session");
  return [
    {
      accessorFn: (r) => r.title,
      cell: ({ row }) => {
        const Icon = KIND_ICONS[row.original.kind];
        return (
          <span className="flex min-w-0 items-start gap-2">
            <Icon aria-hidden="true" className="mt-0.5 size-4 shrink-0 text-subtle-foreground" />
            <span className="min-w-0">
              <span className="sr-only">{KIND_WORDS[row.original.kind].one}: </span>
              <span className="block font-medium [overflow-wrap:break-word]">
                {row.original.title}
              </span>
              <Under entry={row.original} />
            </span>
          </span>
        );
      },
      enableHiding: false,
      id: "title",
      meta: { label: "Title", primary: true, search: true },
      minSize: COL.TITLE_FLOOR,
      size: COL.TICKET,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.kind,
      cell: ({ row }) => (
        <span className="text-muted-foreground text-xs">{KIND_WORDS[row.original.kind].one}</span>
      ),
      filterFn: oneOf,
      id: "kind",
      meta: {
        aside: true,
        filter: true,
        groupLabel: kindLabel,
        label: "Kind",
        valueLabel: kindLabel,
      },
      minSize: COL.COMPACT,
      size: COL.BADGE,
      sortFn: (a, b, id) => kindRank(a.getValue(id)) - kindRank(b.getValue(id)),
    },
    {
      accessorFn: ticketOf,
      cell: ({ row }) =>
        row.original.slug === null ? (
          <span className="text-subtle-foreground text-xs">{main}</span>
        ) : (
          <Tip text={row.original.slug}>
            <span className="min-w-0 text-xs [overflow-wrap:anywhere]">
              {ticketOf(row.original)}
            </span>
          </Tip>
        ),
      filterFn: oneOf,
      id: "ticket",
      meta: {
        aside: true,
        filter: true,
        fromRoom: ROOM_TICKET,
        groupLabel: (v) => (v === "" ? word(vocab, "main-session", { sentence: true }) : String(v)),
        label: "Ticket",
        search: true,
        valueLabel: (v) => (v === "" ? main : String(v)),
      },
      minSize: COL.NAME,
      size: COL.TASK,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.project ?? "",
      cell: ({ getValue }) => {
        const key = String(getValue());
        return key === "" ? (
          <span className="text-subtle-foreground">—</span>
        ) : (
          <span className="text-xs">{projectTitle(key)}</span>
        );
      },
      filterFn: oneOf,
      id: "project",
      meta: {
        filter: true,
        fromRoom: ROOM_PROJECT,
        groupLabel: (v) => (v === "" ? "No project" : projectTitle(String(v))),
        label: "Project",
        valueLabel: (v) => (v === "" ? "none" : projectTitle(String(v))),
      },
      minSize: COL.COMPACT,
      size: COL.NAME,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.session ?? "",
      cell: ({ getValue }) => {
        const session = String(getValue());
        return session === "" ? (
          <span className="text-subtle-foreground text-xs">overlord</span>
        ) : (
          <span className="font-mono text-xs [overflow-wrap:anywhere]">{session}</span>
        );
      },
      filterFn: oneOf,
      id: "session",
      meta: {
        filter: true,
        fromRoom: ROOM_SESSION,
        label: "Session",
        valueLabel: (v) => (v === "" ? "overlord" : String(v)),
      },
      minSize: COL.COMPACT,
      size: COL.NAME,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.createdTs,
      cell: ({ getValue }) => {
        const at = Number(getValue()) * 1000;
        return (
          <Tip text={fullDateTime(at)}>
            <span className="whitespace-nowrap text-muted-foreground text-xs tabular-nums">
              {ago(at, now)}
            </span>
          </Tip>
        );
      },
      id: "created",
      meta: { aside: true, foldLabel: "published", label: "Published" },
      minSize: COL.COMPACT,
      size: COL.TIME,
      sortFn: "basic",
    },
  ];
}
