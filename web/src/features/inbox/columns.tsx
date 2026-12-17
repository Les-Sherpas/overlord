import type { TableTicket, Todo } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { levelName, type RowHooks } from "@overlord/core/inbox/marks";
import type { TodoRow } from "@overlord/core/inbox/rows";
import {
  agedFrom,
  ageTitle,
  askedWord,
  committedTitle,
  dateTime,
  dueOf,
} from "@overlord/core/inbox/todoAge";
import { type MessageState, messageStateLabel } from "@overlord/core/messages/rows";
import { sourceLabel } from "@overlord/core/sources";
import { agoOrDay, msOf, spanShort } from "@overlord/core/time";
import { stateWord, word } from "@overlord/core/vocab";
import { cn } from "cn";
import { CornerDownRightIcon, HandshakeIcon } from "lucide-react";
import { SourceMark, SourceMarks } from "@/components/SourceMark";
import { Badge } from "@/components/ui/badge";
import { useIsMobile } from "@/components/ui/use-mobile";
import { StatusBadge } from "@/features/sessions/StatusBadge";
import { COL } from "@/features/table/columnScale";
import { type Col, oneOf } from "@/features/table/features";
import { followInApp, type InAppLink } from "@/lib/links";
import { columnsText } from "./columns.i18n";
import { LevelPicker, StatePicker } from "./pickers";
import { TodoActions } from "./TodoActions";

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
      title={columnsText("committedTitle", { why: committedTitle(commitment) })}
      variant="accent"
    >
      <HandshakeIcon aria-hidden="true" data-icon="inline-start" />
      <span className={narrow ? "@max-sm/title:sr-only" : undefined}>
        {columnsText("committed")}
      </span>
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
      {verb
        ? todo.cited_ts === null
          ? columnsText("added", { since })
          : columnsText("asked", { since, verb: askedWord(todo) })
        : since}
    </span>
  );
  const due = dueOf(todo, now);
  if (due === null || todo.due_ts === null) {
    return age;
  }
  const dueTitle = columnsText("due", { at: dateTime(todo.due_ts), title });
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

/** The channels a todo came from: their marks, and their names once the column is wide enough. */
function SourceCell({ channels }: { readonly channels: TodoRow["channels"] }) {
  // The channels' names beside their marks once the column is wide enough for them (the reader widens it): narrow,
  // the marks alone (named) leave the title its room. On a phone, under the title, the marks alone.
  return (
    <span className="min-w-0 sm:@container/source sm:block">
      <span className="flex min-w-0 items-center gap-2">
        <SourceMarks channels={channels} />
        <span
          aria-hidden="true"
          className="truncate text-xs text-muted-foreground max-sm:hidden @max-[8rem]/source:hidden"
        >
          {channels.map(sourceLabel).join(", ")}
        </span>
      </span>
    </span>
  );
}

/** A todo's two lines: a dot while unseen, its title and Committed badge, then its sender and text. */
function TitleCell({ todo }: { readonly todo: TodoRow["todo"] }) {
  const sender = todo.sources.find((s) => s.sender !== null)?.sender ?? null;
  // A scout's text often opens with its sender already: say the sender once.
  const text =
    sender !== null && todo.text.startsWith(sender)
      ? todo.text.slice(sender.length).replace(/^\s*[:·—-]\s*/u, "")
      : todo.text;
  const chat = todo.sources.find((s) => s.sender !== null)?.chat ?? todo.sources[0]?.chat ?? null;
  const excerpt = [sender, chat, text].filter((part) => part !== null && part !== "").join(" — ");
  // Two lines, each kept inside the column: the title truncates first, the badge keeps its place (its mark alone
  // when the cell is narrow), the excerpt takes the cell's whole width. On a phone the title may wrap to two lines.
  return (
    <span className="@container/title flex min-w-0 flex-col gap-0.5">
      <span className="relative flex min-w-0 items-center gap-2">
        {todo.unseen ? (
          // In the cell's left padding, centred on the title's first line: the title and the excerpt keep
          // one left edge whether the todo is seen or not.
          <span
            aria-hidden="true"
            className="absolute top-[0.5lh] -left-2.5 size-1.5 -translate-y-1/2 rounded-[1px] bg-primary max-md:-left-2"
            title={columnsText("notSeen")}
          />
        ) : null}
        <span
          className={cn(
            "min-w-0 truncate max-sm:line-clamp-2 max-sm:wrap-break-word max-sm:whitespace-normal",
            todo.unseen ? "font-medium text-foreground" : "text-foreground/90",
          )}
        >
          {todo.title}
        </span>
        {todo.commitment === null ? null : (
          <CommittedBadge commitment={todo.commitment} narrow={true} />
        )}
      </span>
      <span
        // i18n-ignore: an ARIA value
        aria-hidden={excerpt === "" ? "true" : undefined}
        className="min-w-0 truncate text-xs text-muted-foreground"
      >
        {excerpt === "" ? "\u00a0" : excerpt}
      </span>
    </span>
  );
}

/** The ticket carrying a todo, with its state: a link to its session's chat when it has one. */
function TaskCell({
  row,
  sessionChatLink,
  vocab,
}: {
  readonly row: TodoRow;
  readonly sessionChatLink: (ticket: TableTicket) => InAppLink | null;
  readonly vocab: Vocab;
}) {
  const { task, taskStatus } = row;
  if (task === null || taskStatus === null) {
    return <span className="text-subtle-foreground">—</span>;
  }
  const link = sessionChatLink(task);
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
}

/**
 * The Inbox table's columns: the sources, the todo (two lines in every row: a dot while unseen, the title and its
 * Committed badge, then its sender and text receding under it, a blank line when it has neither, so no row is taller
 * than another), its level and its state (each a picker that changes it in place: `pickers.tsx`), the
 * ticket carrying it (a link to its session's chat, `sessionChatLink`), its age from the message it rests on, then its actions
 * (`TodoActions`), which move a row they close off the page at once (`hooks`). The filters are
 * the page's filter bar, not the headers'. With a todo's panel open beside the table (`peek`), the ticket steps out
 * (the panel says it) so the title keeps its room.
 */
export function todoColumns(
  vocab: Vocab,
  now: number,
  sessionChatLink: (ticket: TableTicket) => InAppLink | null,
  { peek, ...hooks }: RowHooks & { readonly peek: boolean },
): Col<TodoRow>[] {
  return [
    {
      // Where an inbound message stands on its reply: the Needs reply filter's grouping; never drawn.
      accessorFn: (r) => r.reply ?? "",
      id: "reply",
      meta: {
        groupLabel: (v) => (v === "" ? columnsText("other") : messageStateLabel(v as MessageState)),
        groupOnly: true,
        label: columnsText("reply"),
      },
    },
    {
      accessorFn: (r) => [...r.channels],
      cell: ({ row }) => <SourceCell channels={row.original.channels} />,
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
        label: columnsText("source"),
        valueLabel: sourceLabel,
      },
      maxSize: COL.ID_CEILING_LONG,
      minSize: COL.ID_FLOOR,
      size: COL.ID,
    },
    {
      accessorFn: (r) => r.todo.title,
      cell: ({ row }) => <TitleCell todo={row.original.todo} />,
      enableHiding: false,
      id: "title",
      meta: {
        className: "max-md:px-1.5 max-md:py-1",
        label: columnsText("title"),
        primary: true,
        search: true,
      },
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.todo.level,
      cell: ({ row }) => <LevelPicker todo={row.original.todo} />,
      filterFn: oneOf,
      id: "level",
      size: COL.BADGE,
      meta: {
        aside: true,
        label: columnsText("priority"),
        valueLabel: (v) => levelName(v as Todo["level"]),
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
      size: COL.STATE,
      meta: {
        aside: true,
        from: "md",
        label: columnsText("state"),
        valueLabel: (v) => stateWord(vocab, "todo", v),
      },
    },
    {
      accessorFn: (r) => r.task?.id ?? "",
      cell: ({ row }) => (
        <TaskCell row={row.original} sessionChatLink={sessionChatLink} vocab={vocab} />
      ),
      id: "task",
      ...(peek ? {} : { minSize: COL.TEXT_FLOOR, size: COL.TASK }),
      meta: {
        ...(peek ? { groupOnly: true } : { from: "lg" }),
        groupLabel: (v) =>
          v === "" ? columnsText("notCarried") : columnsText("carriedBy", { id: v }),
        label: word(vocab, "ticket", { sentence: true }),
      },
      // No `sortFn`: the server orders the page, and it has no key for the ticket a todo is carried by.
    },
    {
      accessorFn: (r) => Math.max(0, now - msOf(agedFrom(r.todo))),
      cell: ({ row }) => <TodoAge now={now} todo={row.original.todo} />,
      id: "age",
      meta: { aside: true, className: "text-right", label: columnsText("age") },
      // "added Dec 16, 2026" on one line.
      size: COL.TIME,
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
      size: COL.MENU,
      meta: {
        className: "py-1 pr-2 pl-1 text-right max-sm:w-14",
        label: columnsText("actions"),
        quiet: true,
      },
    },
  ];
}
