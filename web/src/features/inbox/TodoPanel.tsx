/**
 * One todo's panel, the body of the todo's tab in the right dock (the Inbox portals it there, `ItemSlot`): its sources,
 * title, level, state and age, its whole text and note, the messages it cites, who recorded it, the ticket carrying it, how long it is
 * postponed, then the user's actions on it.
 */

import type { TodoListed } from "@overlord/api/client/types.gen";
import { locale } from "@overlord/core/i18n/language";
import { actionWords, handOffLabel, handOffTip } from "@overlord/core/inbox/actionTips";
import { isCommitNote, type RowHooks } from "@overlord/core/inbox/marks";
import type { TodoRow } from "@overlord/core/inbox/rows";
import { committedTitle } from "@overlord/core/inbox/todoAge";
import { useTodoActions } from "@overlord/core/inbox/useTodoActions";
import { useTodoPanelActions } from "@overlord/core/inbox/useTodoPanelActions";
import { usePanel } from "@overlord/core/panel/context";
import { sourceLabel } from "@overlord/core/sources";
import { msOf } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import {
  ChevronDownIcon,
  CornerDownRightIcon,
  ExternalLink,
  SearchIcon,
  SendIcon,
  Undo2Icon,
} from "lucide-react";
import { type Ref, useId } from "react";
import { SourceMarks } from "@/components/SourceMark";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useIsMobile } from "@/components/ui/use-mobile";
import { DockRow } from "@/features/dock/DockRow";
import { StatusBadge } from "@/features/sessions/StatusBadge";
import { Fact } from "@/features/table/panelParts";
import { useFocusedRef } from "@/lib/focusedRef";
import { followInApp, type InAppLink } from "@/lib/links";
import { PhoneMore, PrimaryPair, Tip } from "./actionGroups";
import { CommittedBadge, TodoAge } from "./columns";
import { FollowupList } from "./followups";
import { LevelPicker, StatePicker } from "./pickers";
import { TodoActions } from "./TodoActions";
import { todoPanelText } from "./TodoPanel.i18n";

/** An instant as the reader's locale writes a date and a time. */
const dateTime = (ms: number) =>
  new Date(ms).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" });

export function TodoPanel({
  row,
  sessionChatLink,
  ref,
  now,
  onClose,
  onLeave,
  onStay,
}: RowHooks & {
  readonly row: TodoRow;
  /** The carrying ticket's session chat; null when it has no session, or the todo no ticket. */
  readonly sessionChatLink: InAppLink | null;
  readonly ref: Ref<HTMLElement>;
  readonly now: number;
  readonly onClose: () => void;
}) {
  const { todo, channels, task, taskStatus } = row;
  const { vocab } = usePanel();
  const titleId = useId();
  // The panel is portaled into the dock once its tab's body exists: it takes the focus as it mounts (a row swapped in is
  // a new mount, keyed by id), so Escape and its actions answer at once.
  const focused = useFocusedRef(ref);
  return (
    <section
      aria-labelledby={titleId}
      className="flex min-h-0 flex-1 flex-col overflow-y-auto outline-none"
      onKeyDown={(event) => {
        const inside = event.target instanceof Node && event.currentTarget.contains(event.target);
        if (event.key === "Escape" && inside && !event.defaultPrevented) {
          event.preventDefault();
          onClose();
        }
      }}
      ref={focused}
      tabIndex={-1}
    >
      <DockRow
        facts={
          <>
            <SourceMarks channels={channels} />
            <span aria-hidden="true" className="min-w-0 truncate">
              {channels.map(sourceLabel).join(", ")}
            </span>
          </>
        }
      />
      <div className="flex flex-col gap-2 border-b border-border-faint px-4 pt-4 pb-3">
        <h2 className="text-base font-semibold text-pretty" id={titleId}>
          {todo.title}
        </h2>
        <div className="flex flex-wrap items-center gap-1 text-sm">
          <LevelPicker todo={todo} variant="chip" />
          <StatePicker onLeave={onLeave} onStay={onStay} todo={todo} variant="chip" />
          <TodoAge now={now} todo={todo} verb />
          {todo.commitment === null ? null : <CommittedBadge commitment={todo.commitment} />}
        </div>
        {todo.commitment === null ? null : (
          <p className="text-xs text-muted-foreground">{committedTitle(todo.commitment)}.</p>
        )}
      </div>
      <div className="flex flex-col gap-5 p-4 text-sm">
        <div className="flex flex-col gap-2">
          <p className="whitespace-pre-wrap text-pretty [overflow-wrap:anywhere]">{todo.text}</p>
          {todo.note === "" || isCommitNote(todo) ? null : (
            <p className="text-muted-foreground">{todo.note}</p>
          )}
        </div>
        <dl className="grid grid-cols-[7rem_minmax(0,1fr)] content-start gap-x-3 gap-y-2">
          <SourceFacts sources={todo.sources} />
          {todo.recorded_by === null ? null : (
            <Fact label={todoPanelText("recordedBy")}>{todo.recorded_by}</Fact>
          )}
          {task === null || taskStatus === null ? null : (
            <Fact label={word(vocab, "ticket", { sentence: true })}>
              <Carried
                link={sessionChatLink}
                status={<StatusBadge status={taskStatus} vocab={vocab} />}
              >
                <span className="font-mono text-xs text-subtle-foreground">{task.id}</span>{" "}
                {task.title}
              </Carried>
            </Fact>
          )}
          {todo.state === "postponed" ? (
            <Fact label={todoPanelText("postponedUntil")}>
              {todo.postponed_until === null
                ? todoPanelText("forever")
                : dateTime(msOf(todo.postponed_until))}
            </Fact>
          ) : null}
        </dl>
        <FollowupList todo={todo} />
        <Actions onLeave={onLeave} onStay={onStay} todo={todo} />
      </div>
    </section>
  );
}

/** The messages the todo cites: each one's channel, sender and chat, when it was sent, and a link to it in its service. */
function SourceFacts({ sources }: { readonly sources: TodoListed["sources"] }) {
  if (sources.length === 0) {
    return null;
  }
  return (
    <Fact label={todoPanelText("messages", { n: sources.length })}>
      <ul className="flex flex-col gap-1.5">
        {sources.map((s) => (
          <li className="flex flex-wrap items-center gap-x-2" key={`${s.channel}/${s.msg_id}`}>
            <span>
              {[sourceLabel(s.channel), s.sender, s.chat]
                .filter((part) => part !== null && part !== "")
                .join(" · ")}
            </span>
            {s.msg_ts === null ? null : (
              <span className="text-xs text-muted-foreground">{dateTime(msOf(s.msg_ts))}</span>
            )}
            {s.permalink === null ? null : (
              <a
                className="inline-flex items-center gap-1 text-primary underline-offset-2 hover:underline"
                href={s.permalink}
                rel="noreferrer"
                target="_blank"
              >
                {todoPanelText("open")}
                <ExternalLink aria-hidden="true" className="size-3" />
                <span className="sr-only">
                  {todoPanelText("openIn", { channel: sourceLabel(s.channel) })}
                </span>
              </a>
            )}
          </li>
        ))}
      </ul>
    </Fact>
  );
}

/** The ticket carrying the todo: a link to its session's chat when it has one. */
function Carried({
  link,
  status,
  children,
}: {
  readonly link: InAppLink | null;
  readonly status: React.ReactNode;
  readonly children: React.ReactNode;
}) {
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
      <CornerDownRightIcon
        aria-hidden="true"
        className="size-3.5 shrink-0 text-subtle-foreground"
      />
      {link === null ? (
        <span className="min-w-0">{children}</span>
      ) : (
        <a
          className="min-w-0 rounded-sm hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
          href={link.href}
          onClick={(event) => followInApp(event, link.follow)}
        >
          {children}
        </a>
      )}
      {status}
    </span>
  );
}

/**
 * The user's actions on the todo. A phone leads with Done and Postpone and keeps the rest one tap away (`PhoneActions`);
 * elsewhere the shared groups (Hand off, Postpone; Done, Cancelled, Stale, Noise), with the panel's own: Investigate among
 * the actions, the triage states the user may set by hand under More among the marks, and Undo, which puts back the
 * state before the todo's last change, after both, drawn only while there is a change to put back.
 */
function Actions({ todo, onLeave, onStay }: RowHooks & { readonly todo: TodoListed }) {
  const phone = useIsMobile();
  return phone ? (
    <PhoneActions onLeave={onLeave} onStay={onStay} todo={todo} />
  ) : (
    <PanelActions onLeave={onLeave} onStay={onStay} todo={todo} />
  );
}

/** What Investigate does, said where a finger can read it. */
function investigateTip(noun: string): string {
  return todoPanelText("investigateTip", { todo: noun });
}

function PanelActions({ todo, onLeave, onStay }: RowHooks & { readonly todo: TodoListed }) {
  const { vocab } = usePanel();
  const { investigate, markAs, nothingToUndo, others, undo } = useTodoPanelActions(todo);
  return (
    <div className="flex flex-col items-start gap-2">
      <TodoActions
        actions={
          <Tip side="top" text={investigateTip(word(vocab, "todo"))}>
            <Button onClick={investigate} size="sm" variant="outline">
              <SearchIcon aria-hidden="true" data-icon="inline-start" />
              {todoPanelText("investigate")}
            </Button>
          </Tip>
        }
        marks={
          others.length === 0 ? null : (
            <DropdownMenu>
              <DropdownMenuTrigger
                render={
                  <Button size="sm" variant="outline">
                    {todoPanelText("more")}
                    <ChevronDownIcon data-icon="inline-end" />
                  </Button>
                }
              />
              <DropdownMenuContent align="start">
                <DropdownMenuGroup>
                  <DropdownMenuLabel>{todoPanelText("markAs")}</DropdownMenuLabel>
                  {others.map((s) => (
                    <DropdownMenuItem key={s} onClick={() => markAs(s)}>
                      {word(vocab, `menu.todo.${s}`, { sentence: true })}
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          )
        }
        onLeave={onLeave}
        onStay={onStay}
        todo={todo}
        variant="panel"
      />
      {nothingToUndo ? null : (
        <Button onClick={undo} size="sm" variant="ghost">
          <Undo2Icon aria-hidden="true" data-icon="inline-start" />
          {todoPanelText("undo")}
        </Button>
      )}
    </div>
  );
}

/**
 * A phone's actions: Done (the primary button) and Postpone side by side, Hand off and Investigate under them with what
 * each does, a More menu for Cancelled, Stale, Noise and the triage states, and Undo as a quiet link while there is a
 * change to put back.
 */
function PhoneActions({ todo, onLeave, onStay }: RowHooks & { readonly todo: TodoListed }) {
  const { vocab } = usePanel();
  const handlers = useTodoActions(todo, { onLeave, onStay });
  const { investigate, markAs, nothingToUndo, others, undo } = useTodoPanelActions(todo);
  const { handOff } = handlers;
  const noun = word(vocab, "todo");
  return (
    <div className="flex flex-col gap-3">
      <section
        aria-label={todoPanelText("actions", { todo: word(vocab, "todo", { sentence: true }) })}
        className="flex flex-col gap-2"
      >
        <div className="flex gap-2">
          <PrimaryPair handlers={handlers} stretch />
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            className="data-disabled:opacity-50"
            disabled={handOff.why !== null}
            focusableWhenDisabled
            onClick={handOff.why === null ? handOff.run : undefined}
            size="sm"
            variant="outline"
          >
            <SendIcon aria-hidden="true" data-icon="inline-start" />
            {handOffLabel()}
          </Button>
          <Button onClick={investigate} size="sm" variant="outline">
            <SearchIcon aria-hidden="true" data-icon="inline-start" />
            {todoPanelText("investigate")}
          </Button>
          <PhoneMore
            handlers={handlers}
            marks={others.map((s) => (
              <DropdownMenuItem key={s} onClick={() => markAs(s)}>
                {word(vocab, `menu.todo.${s}`, { sentence: true })}
              </DropdownMenuItem>
            ))}
          />
        </div>
        <p className="text-xs text-pretty text-muted-foreground">
          <span className="font-medium text-foreground">{handOffLabel()}</span>{" "}
          {handOff.why ?? handOffTip(actionWords(vocab, 1))}
        </p>
        <p className="text-xs text-pretty text-muted-foreground">
          <span className="font-medium text-foreground">{todoPanelText("investigate")}</span>{" "}
          {investigateTip(noun)}
        </p>
      </section>
      {nothingToUndo ? null : (
        <Button className="self-start px-0" onClick={undo} size="sm" variant="link">
          <Undo2Icon aria-hidden="true" data-icon="inline-start" />
          {todoPanelText("undo")}
        </Button>
      )}
    </div>
  );
}
