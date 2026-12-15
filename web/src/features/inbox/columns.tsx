import type { TableTicket, Todo } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import type { RowHooks } from "@overlord/core/inbox/marks";
import type { TodoRow } from "@overlord/core/inbox/rows";
import {
  agedFrom,
  ageTitle,
  askedWord,
  COMMITTED_TITLES,
  dateTime,
  dueOf,
} from "@overlord/core/inbox/todoAge";
import { sourceLabel } from "@overlord/core/sources";
import { agoOrDay, msOf, spanShort } from "@overlord/core/time";
import { stateWord, word } from "@overlord/core/vocab";
import { cn } from "cn";
import { CornerDownRightIcon, HandshakeIcon, TriangleAlertIcon } from "lucide-react";
import { SourceMark, SourceMarks } from "@/components/SourceMark";
import { Badge, BRACKET_TAG } from "@/components/ui/badge";
import { useIsMobile } from "@/components/ui/use-mobile";
import { StatusBadge } from "@/features/sessions/StatusBadge";
import { type Col, oneOf } from "@/features/table/features";
import { followInApp, type InAppLink } from "@/lib/links";
import { LevelPicker, StatePicker } from "./pickers";
import { TodoActions } from "./TodoActions";

/** How many of a priority mark's three bars a level fills; critical draws its own mark. */
const BARS: Readonly<Record<Exclude<Todo["level"], "CRITICAL" | "NONE">, number>> = {
  HIGH: 3,
  LOW: 1,
  MEDIUM: 2,
};

/** Each level's tone: high in the warn hue, medium the text's, low receding. */
const LEVEL_TONES: Readonly<Record<Exclude<Todo["level"], "CRITICAL" | "NONE">, string>> = {
  HIGH: "text-warn",
  LOW: "text-subtle-foreground",
  MEDIUM: "text-muted-foreground",
};

/** A priority mark: three bars, the first `filled` of them drawn full. */
function Bars({ filled }: { readonly filled: number }) {
  return (
    <svg aria-hidden="true" className="size-3 shrink-0" viewBox="0 0 12 12">
      {[0, 1, 2].map((i) => (
        <rect
          fill="currentColor"
          height={4 + i * 3}
          key={i}
          opacity={i < filled ? 1 : 0.25}
          rx="0.75"
          width="2.5"
          x={1 + i * 3.75}
          y={11 - (4 + i * 3)}
        />
      ))}
    </svg>
  );
}

/**
 * A todo's level, scanned at a glance: critical as the destructive triplet with an alert mark, the one loud thing in a
 * column; high, medium and low as three bars filled by rank and named beside them, high in the warn hue, low receding;
 * none as nothing. Where none must still be seen, `none` draws it: `bars` the three bars empty, unnamed (a control
 * The user clicks to set one), `named` the empty bars and its name (a menu's option). `brief` draws the mark alone on a
 * phone, the word said to a screen reader only.
 */
export function LevelBadge({
  level,
  none,
  brief = false,
}: {
  readonly level: Todo["level"];
  readonly none?: "bars" | "named";
  readonly brief?: boolean;
}) {
  if (level === "NONE") {
    return none === undefined ? (
      <span className="sr-only">no priority</span>
    ) : (
      <span className="inline-flex items-center gap-1.5 text-xs text-subtle-foreground">
        <Bars filled={0} />
        <span className={none === "bars" ? "sr-only" : undefined}>
          {none === "bars" ? "no priority" : "none"}
        </span>
      </span>
    );
  }
  // `brief` (a phone's row, where the line has room for marks only): the word stays for a screen reader.
  const wordClass = brief ? "max-md:sr-only" : undefined;
  if (level === "CRITICAL") {
    return (
      <Badge className={brief ? "max-md:px-1" : undefined} variant="destructive">
        <TriangleAlertIcon aria-hidden="true" />
        <span className={wordClass}>critical</span>
      </Badge>
    );
  }
  return (
    <span className={`inline-flex items-center gap-1.5 text-xs ${LEVEL_TONES[level]}`}>
      <Bars filled={BARS[level]} />
      <span className={wordClass}>{level.toLowerCase()}</span>
    </span>
  );
}

/** A todo's state as a badge: an ask in the info tone, an error in the destructive one, the rest plain. */
export function TodoStateBadge({
  state,
  vocab,
}: {
  readonly state: string;
  readonly vocab: Vocab;
}) {
  let tone: "info" | "destructive" | "outline" = "outline";
  if (state === "ask") {
    tone = "info";
  } else if (state === "error") {
    tone = "destructive";
  }
  // A state is a bracketed tag, like a terminal's status column: `[in progress]`. The brackets are drawn, never read.
  return (
    <Badge className={BRACKET_TAG} variant={tone === "outline" ? "ghost" : tone}>
      {stateWord(vocab, "todo", state)}
    </Badge>
  );
}

/**
 * A todo the user committed to: they accepted what its sender asked of them, or said themself they would do it. `narrow` draws it
 * as its mark alone once the title cell it sits in (the `@container/title` around it) is narrower than 24rem, so it
 * never pushes past its column; its word stays for a screen reader and its tooltip says it.
 */
export function CommittedBadge({
  commitment,
  narrow = false,
}: {
  readonly commitment: NonNullable<Todo["commitment"]>;
  readonly narrow?: boolean;
}) {
  return (
    <Badge
      className={narrow ? "@max-sm/title:px-1.5" : undefined}
      title={`Committed: ${COMMITTED_TITLES[commitment]}`}
      variant="accent"
    >
      <HandshakeIcon aria-hidden="true" data-icon="inline-start" />
      <span className={narrow ? "@max-sm/title:sr-only" : undefined}>Committed</span>
    </Badge>
  );
}

/**
 * A todo's age wherever it shows (the Inbox's Age column, its panel, the Brief): when it was requested, the message it
 * rests on, never when overdue or the scout recorded it; `2h ago` under a week and `30 Oct` past it. With `verb` (the
 * panel, the Brief) it says who: `asked 3d ago`, `you said 3d ago` for a commitment the user made themself. A todo resting
 * on no dated message says when it was added instead (`added 2h ago`). An open commitment with a deadline says when it
 * is due (`due tomorrow`), and an overdue one stands out in the destructive triplet (`overdue 2d`); with `verb` its
 * request's age follows. The exact instants and the channel are in its tooltip.
 */
export function TodoAge({
  todo,
  now,
  verb = false,
}: {
  readonly todo: Todo;
  readonly now: number;
  readonly verb?: boolean;
}) {
  const title = ageTitle(todo);
  const phone = useIsMobile();
  const from = msOf(agedFrom(todo));
  // A phone's second line has room for the age alone: `3d`, not `asked 3d ago`.
  const since = phone && !verb ? spanShort(Math.max(0, now - from)) : agoOrDay(from, now);
  const age = (
    <span className="text-xs text-muted-foreground tabular-nums" title={title}>
      {verb ? (todo.cited_ts === null ? `added ${since}` : `${askedWord(todo)} ${since}`) : since}
    </span>
  );
  const due = dueOf(todo, now);
  if (due === null || todo.due_ts === null) {
    return age;
  }
  const dueTitle = `Due ${dateTime(todo.due_ts)}. ${title}`;
  const deadline = due.overdue ? (
    <Badge className="tabular-nums" title={dueTitle} variant="destructive">
      {due.text}
    </Badge>
  ) : (
    <span className="text-xs text-foreground tabular-nums" title={dueTitle}>
      {due.text}
    </span>
  );
  return verb ? (
    <>
      {deadline}
      {age}
    </>
  ) : (
    deadline
  );
}

/**
 * The Inbox table's columns: the sources, the todo (two lines in every row: a dot while unseen, the title and its
 * Committed badge, then its sender and text receding under it, a blank line when it has neither, so no row is taller
 * than another), its level and its state (each a picker that changes it in place: `pickers.tsx`), the
 * ticket carrying it (a link to its session's chat, `taskLink`), its age from the message it rests on, then its actions
 * (`TodoActions`), which move a row they close off the page at once (`hooks`). The filters are
 * the page's filter bar, not the headers'. With a todo's panel open beside the table (`peek`), the ticket steps out
 * (the panel says it) so the title keeps its room.
 */
export function todoColumns(
  vocab: Vocab,
  now: number,
  taskLink: (s: TableTicket) => InAppLink | null,
  { peek, ...hooks }: RowHooks & { readonly peek: boolean },
): Col<TodoRow>[] {
  return [
    {
      accessorFn: (r) => [...r.channels],
      cell: ({ row }) => {
        const { channels } = row.original;
        // The channels' names beside their marks once the column is wide enough for them (the reader widens it): narrow,
        // the marks alone (named) leave the title its room. On a phone, under the title, the marks alone.
        return (
          <span className="min-w-0 sm:@container/source sm:block">
            <span className="flex min-w-0 items-center gap-2">
              <SourceMarks channels={channels} />
              <span
                aria-hidden="true"
                className="truncate text-xs text-muted-foreground max-sm:hidden @max-[7rem]/source:hidden"
              >
                {channels.map(sourceLabel).join(", ")}
              </span>
            </span>
          </span>
        );
      },
      enableSorting: false,
      filterFn: oneOf,
      getGroupingValue: (r) => r.channels[0] ?? "",
      id: "source",
      meta: {
        aside: true,
        // Grouped by its first channel, the cell still shows every channel the todo came from.
        keepWhenGrouped: true,
        groupLabel: (v) => (
          <span className="inline-flex items-center gap-2">
            <SourceMark channel={v} decorative={true} />
            {sourceLabel(v)}
          </span>
        ),
        label: "Source",
        valueLabel: sourceLabel,
      },
      maxSize: 320,
      minSize: 40,
      size: 56,
    },
    {
      accessorFn: (r) => r.todo.title,
      cell: ({ row }) => {
        const t = row.original.todo;
        const sender = t.sources.find((s) => s.sender !== null)?.sender ?? null;
        // A scout's text often opens with its sender already: say the sender once.
        const text =
          sender !== null && t.text.startsWith(sender)
            ? t.text.slice(sender.length).replace(/^\s*[:·—-]\s*/u, "")
            : t.text;
        const excerpt = [sender, text].filter((part) => part !== null && part !== "").join(" — ");
        // Two lines, each kept inside the column: the title truncates first, the badge keeps its place (its mark alone
        // when the cell is narrow), the excerpt takes the cell's whole width. On a phone the title may wrap to two lines.
        return (
          <span className="@container/title flex min-w-0 flex-col gap-0.5">
            <span className="relative flex min-w-0 items-center gap-2">
              {t.unseen ? (
                // In the cell's left padding, centred on the title's first line: the title and the excerpt keep
                // one left edge whether the todo is seen or not.
                <span
                  aria-hidden="true"
                  className="absolute top-[0.5lh] -left-2.5 size-1.5 -translate-y-1/2 rounded-[1px] bg-primary max-md:-left-2"
                  title="Not seen yet"
                />
              ) : null}
              <span
                className={cn(
                  "min-w-0 truncate max-sm:line-clamp-2 max-sm:wrap-break-word max-sm:whitespace-normal",
                  t.unseen ? "font-medium text-foreground" : "text-foreground/90",
                )}
              >
                {t.title}
              </span>
              {t.commitment === null ? null : (
                <CommittedBadge commitment={t.commitment} narrow={true} />
              )}
            </span>
            <span
              aria-hidden={excerpt === "" ? "true" : undefined}
              className="min-w-0 truncate text-xs text-muted-foreground"
            >
              {excerpt === "" ? "\u00a0" : excerpt}
            </span>
          </span>
        );
      },
      enableHiding: false,
      id: "title",
      meta: { className: "max-md:px-1.5 max-md:py-1", label: "Title", primary: true, search: true },
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.todo.level,
      cell: ({ row }) => <LevelPicker todo={row.original.todo} />,
      filterFn: oneOf,
      id: "level",
      size: 128,
      meta: {
        aside: true,
        label: "Priority",
        valueLabel: (v) => (v === "NONE" ? "none" : v.toLowerCase()),
      },
    },
    {
      // The filter and the sort are the server's, which read the real state.
      accessorFn: (r) => r.todo.state,
      cell: ({ row }) => (
        <StatePicker onLeave={hooks.onLeave} onStay={hooks.onStay} todo={row.original.todo} />
      ),
      filterFn: oneOf,
      id: "state",
      size: 144,
      meta: {
        aside: true,
        from: "md",
        label: "State",
        valueLabel: (v) => stateWord(vocab, "todo", v),
      },
    },
    {
      accessorFn: (r) => r.task?.id ?? "",
      cell: ({ row }) => {
        const { task, taskStatus } = row.original;
        if (task === null || taskStatus === null) {
          return <span className="text-subtle-foreground">—</span>;
        }
        const link = taskLink(task);
        const carried = (
          <>
            <CornerDownRightIcon
              aria-hidden="true"
              className="size-3.5 shrink-0 text-subtle-foreground"
            />
            <span className="font-mono text-xs text-subtle-foreground">{task.id}</span>
            <span className="min-w-0 flex-1 truncate">{task.title}</span>
            <StatusBadge status={taskStatus} vocab={vocab} />
          </>
        );
        return link === null ? (
          <span className="flex w-full min-w-0 items-center gap-2" title={task.title}>
            {carried}
          </span>
        ) : (
          <a
            className="flex w-full min-w-0 items-center gap-2 rounded-md hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
            href={link.href}
            onClick={(event) => followInApp(event, link.follow)}
            title={task.title}
          >
            {carried}
          </a>
        );
      },
      id: "task",
      ...(peek ? {} : { minSize: 120, size: 240 }),
      meta: {
        ...(peek ? { groupOnly: true } : { from: "lg" }),
        groupLabel: (v) => (v === "" ? "Not carried" : `Carried by ${v}`),
        label: word(vocab, "ticket", { sentence: true }),
      },
      // No `sortFn`: the server orders the page, and it has no key for the ticket a todo is carried by.
    },
    {
      accessorFn: (r) => Math.max(0, now - msOf(agedFrom(r.todo))),
      cell: ({ row }) => <TodoAge now={now} todo={row.original.todo} />,
      id: "age",
      meta: { aside: true, className: "text-right", label: "Age" },
      // "added Dec 16, 2026" on one line.
      size: 136,
      sortFn: "basic",
    },
    {
      cell: ({ row }) => (
        <TodoActions
          onLeave={hooks.onLeave}
          onStay={hooks.onStay}
          todo={row.original.todo}
          variant="row"
        />
      ),
      enableHiding: false,
      enableResizing: false,
      enableSorting: false,
      id: "actions",
      size: 48,
      meta: {
        className: "py-1 pr-2 pl-1 text-right max-sm:w-14",
        label: "Actions",
        quiet: true,
      },
    },
  ];
}
