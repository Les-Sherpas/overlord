/**
 * A todo's follow-ups: what the scout proposed the user do about the message it rests on, each carried out only once they
 * confirm it.
 *
 * - A **decision** (a yes/no question): Yes or No drafts their answer in their voice; they edit it and send it on the
 *   message's channel to its sender (or copies it where overlord can't send there). The todo closes.
 * - A **commitment** asked of them (something the sender asks them to take on): Accept sends a short acknowledgement at
 *   once and puts the todo in progress, committed; Refuse drafts their refusal (with their reason), which they edit and
 *   send. One they made themself, in their own message, has nothing to answer: the panel says to whom and when.
 * - Once a committed todo is done, **Tell them it's done** drafts the message telling its person so, in their voice; they
 *   edit it and send it on the commitment's channel (or copies it).
 * - A **calendar** change (create, update or delete one event): an update or a delete first has overlord find the
 *   event, then shows the exact change; Confirm has overlord make it, through their Google calendar.
 */

import type { Followup, TodoListed } from "@overlord/api/client/types.gen";
import {
  acceptFollowup,
  actionable,
  calendarName,
  calendarVerb,
  dayOf,
  destination,
  dismissFollowup,
  doneReply,
  dueDay,
  madeByUser,
  type Opening,
  offersDone,
  outcome,
  repeatsTitle,
  STALL_STEP_MS,
  shownFollowups,
  stalled,
  when,
} from "@overlord/core/inbox/followups";
import { useNowEvery } from "@overlord/core/now";
import type { Act } from "@overlord/core/panel/actions";
import { usePanel } from "@overlord/core/panel/context";
import { sourceLabel } from "@overlord/core/sources";
import { word } from "@overlord/core/vocab";
import {
  CalendarIcon,
  CheckIcon,
  ExternalLink,
  HandshakeIcon,
  MessageSquareReplyIcon,
  RotateCcwIcon,
  SendIcon,
  XIcon,
} from "lucide-react";
import { type ReactNode, useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import {
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
} from "@/components/ui/dropdown-menu";
import { Spinner } from "@/components/ui/spinner";
import { Tip } from "./actionGroups";
import { AnswerBody, CalendarBody } from "./followupBodies";
import { followupsPanelText } from "./followups.i18n";
/**
 * The side panel's "Follow up": each follow-up the scout proposed, with its buttons, or what it did. Nothing shows
 * when there is none. On a touch screen, where the ✕'s tooltip never reaches a finger, its words sit once under the
 * heading while a follow-up still offers it.
 */
export function FollowupList({ todo }: { readonly todo: TodoListed }) {
  const shown = shownFollowups(todo);
  const [opening, setOpening] = useState<Opening | null>(null);
  const now = useNowEvery(STALL_STEP_MS);
  const headingId = useId();
  if (shown.length === 0) {
    return null;
  }
  const asideOffered = shown.some((followup) => offersAside(followup, now));
  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-2">
      <h3 className="text-xs font-medium text-muted-foreground" id={headingId}>
        {followupsPanelText("followUp")}
      </h3>
      {asideOffered ? (
        <p className="hidden text-xs text-muted-foreground pointer-coarse:block">
          {followupsPanelText("asideHint")}
        </p>
      ) : null}
      <ul className="flex flex-col divide-y divide-border-faint rounded-lg border border-border">
        {shown.map((followup) => (
          <li className="flex flex-col gap-2 px-3 py-2.5" key={followup.id}>
            <FollowupItem followup={followup} now={now} onOpen={setOpening} todo={todo} />
          </li>
        ))}
      </ul>
      {opening === null ? null : (
        <FollowupDialog onClose={() => setOpening(null)} opening={opening} todo={todo} />
      )}
    </section>
  );
}

/** Whether a follow-up shows its ✕: neither settled nor still at work. */
function offersAside(followup: Followup, now: number): boolean {
  const busy =
    (followup.state === "looking" || followup.state === "sending") && !stalled(followup, now);
  return followup.state !== "done" && !busy;
}

/** One follow-up in the panel: what it asks, and its buttons or its outcome. */
function FollowupItem({
  followup,
  now,
  onOpen,
  todo,
}: {
  readonly followup: Followup;
  readonly now: number;
  readonly onOpen: (o: Opening) => void;
  readonly todo: TodoListed;
}) {
  const { act, project } = usePanel();
  const busy =
    (followup.state === "looking" || followup.state === "sending") && !stalled(followup, now);
  const aside = offersAside(followup, now);
  const reply = followup.kind === "commitment" ? doneReply(todo) : undefined;
  return (
    <>
      <div className="flex items-start gap-2">
        <FollowupIcon followup={followup} />
        <div className="min-w-0 flex-1">
          <FollowupSummary followup={followup} todoTitle={todo.title} />
        </div>
        {aside ? (
          <Tip side="top" text={followupsPanelText("asideTip")}>
            <Button
              aria-label={followupsPanelText("setAside")}
              className="-my-1 text-muted-foreground pointer-coarse:size-11"
              onClick={() => act(dismissFollowup(followup, project))}
              size="icon-xs"
              variant="ghost"
            >
              <XIcon aria-hidden="true" />
            </Button>
          </Tip>
        ) : null}
      </div>
      {followup.state === "failed" && followup.error !== null ? (
        <p className="text-xs text-destructive [overflow-wrap:anywhere]">{followup.error}</p>
      ) : null}
      {followup.state === "done" && !madeByUser(followup) ? <Outcome followup={followup} /> : null}
      {busy ? <Waiting followup={followup} /> : null}
      {aside ? (
        <div className="flex flex-wrap gap-2">
          <FollowupButtons followup={followup} now={now} onOpen={onOpen} />
        </div>
      ) : null}
      {reply?.state === "done" ? <Outcome followup={reply} /> : null}
      {reply?.state === "sending" ? <Waiting followup={reply} /> : null}
      {reply?.state === "failed" && reply.error !== null ? (
        <p className="text-xs text-destructive [overflow-wrap:anywhere]">{reply.error}</p>
      ) : null}
      {offersDone(todo, followup) && reply?.state !== "sending" ? (
        <div className="flex flex-wrap gap-2">
          <Tip side="top" text={followupsPanelText("doneTip", { to: destination(followup) })}>
            <Button
              onClick={() => onOpen({ answer: "done", id: followup.id })}
              size="sm"
              variant="outline"
            >
              <SendIcon aria-hidden="true" data-icon="inline-start" />
              {followupsPanelText("tellDone")}
            </Button>
          </Tip>
        </div>
      ) : null}
    </>
  );
}

function FollowupIcon({ followup }: { readonly followup: Followup }) {
  const className = "mt-0.5 size-4 shrink-0 text-subtle-foreground";
  if (followup.kind === "calendar") {
    return <CalendarIcon aria-hidden="true" className={className} />;
  }
  if (followup.kind === "commitment") {
    return <HandshakeIcon aria-hidden="true" className={className} />;
  }
  return <MessageSquareReplyIcon aria-hidden="true" className={className} />;
}

/** What the follow-up is about: the question, the ask and its deadline, or the event and its calendar. */
function FollowupSummary({
  followup,
  todoTitle,
}: {
  readonly followup: Followup;
  readonly todoTitle: string;
}) {
  if (followup.kind === "decision" && followup.decision !== null) {
    return <p className="text-pretty">{followup.decision.question}</p>;
  }
  if (followup.kind === "commitment" && followup.commitment !== null) {
    const to = followup.commitment.to;
    const due = dueDay(followup.commitment.due);
    // The panel's title already says what was asked: the follow-up adds only when it is due.
    const repeated = due !== null && repeatsTitle(followup.commitment.ask, todoTitle);
    return (
      <>
        <p className="text-pretty">
          {repeated ? (
            <span className="text-muted-foreground">{followupsPanelText("by", { due })}</span>
          ) : (
            <>
              {followup.commitment.ask}
              {due === null ? null : (
                <span className="text-muted-foreground">
                  {" "}
                  · {followupsPanelText("by", { due })}
                </span>
              )}
            </>
          )}
        </p>
        {madeByUser(followup) ? (
          <p className="text-xs text-muted-foreground">
            {followupsPanelText("committed", {
              channel: sourceLabel(followup.target.channel),
              on:
                followup.target.msg_ts === null
                  ? ""
                  : followupsPanelText("committedOn", { day: dayOf(followup.target.msg_ts) }),
              to: to === null ? "" : followupsPanelText("committedTo", { to }),
            })}
          </p>
        ) : null}
      </>
    );
  }
  const spec = followup.calendar;
  if (spec === null) {
    return null;
  }
  const title = spec.event.title ?? spec.match?.title ?? followupsPanelText("anEvent");
  const at = when(spec.event) ?? when({ start: spec.match?.start });
  return (
    <p className="text-pretty">
      {title}
      <span className="text-muted-foreground">
        {at === null ? "" : ` · ${at}`} · {calendarName(followup)}
      </span>
    </p>
  );
}

function Outcome({ followup }: { readonly followup: Followup }) {
  const { text, link } = outcome(followup);
  return (
    <p className="flex flex-wrap items-center gap-x-2 text-xs text-ok">
      <CheckIcon aria-hidden="true" className="size-3.5" />
      {text}
      {link === null ? null : (
        <a
          className="inline-flex items-center gap-1 text-primary underline-offset-2 hover:underline"
          href={link}
          rel="noreferrer"
          target="_blank"
        >
          {followupsPanelText("open")}
          <ExternalLink aria-hidden="true" className="size-3" />
          <span className="sr-only">{followupsPanelText("openEvent")}</span>
        </a>
      )}
    </p>
  );
}

/** Overlord carrying an order out, or an answer on its way. */
function Waiting({ followup }: { readonly followup: Followup }) {
  const { vocab } = usePanel();
  const who = word(vocab, followup.scout ?? "overlord", { sentence: true });
  const text =
    followup.kind !== "calendar"
      ? followupsPanelText("sending")
      : followupsPanelText(followup.state === "looking" ? "finding" : "making", {
          calendar: calendarName(followup),
          scout: who,
        });
  return (
    <p className="flex items-center gap-2 text-xs text-muted-foreground" role="status">
      <Spinner aria-hidden="true" className="size-3.5" />
      {text}
    </p>
  );
}

/** The follow-up's buttons: Yes and No, Accept and Refuse, or the one calendar change. */
function FollowupButtons({
  followup,
  now,
  onOpen,
}: {
  readonly followup: Followup;
  readonly now: number;
  readonly onOpen: (o: Opening) => void;
}) {
  const { act, project } = usePanel();
  const again = followup.state === "failed" || stalled(followup, now);
  if (followup.kind === "decision" && followup.decision !== null) {
    return (
      <>
        <Tip side="top" text={followupsPanelText("yesTip", { text: followup.decision.yes })}>
          <Button
            onClick={() => onOpen({ answer: "yes", id: followup.id })}
            size="sm"
            variant="outline"
          >
            <CheckIcon aria-hidden="true" data-icon="inline-start" />
            {followupsPanelText("yes")}
          </Button>
        </Tip>
        <Tip side="top" text={followupsPanelText("noTip", { text: followup.decision.no })}>
          <Button
            onClick={() => onOpen({ answer: "no", id: followup.id })}
            size="sm"
            variant="outline"
          >
            <XIcon aria-hidden="true" data-icon="inline-start" />
            {followupsPanelText("no")}
          </Button>
        </Tip>
      </>
    );
  }
  if (followup.kind === "commitment") {
    return (
      <>
        <Tip side="top" text={followupsPanelText("acceptTip", { to: destination(followup) })}>
          <Button
            onClick={() => act(acceptFollowup(followup, project))}
            size="sm"
            variant="outline"
          >
            <CheckIcon aria-hidden="true" data-icon="inline-start" />
            {followupsPanelText("accept")}
          </Button>
        </Tip>
        <Tip side="top" text={followupsPanelText("refuseTip")}>
          <Button
            onClick={() => onOpen({ answer: "no", id: followup.id })}
            size="sm"
            variant="outline"
          >
            <XIcon aria-hidden="true" data-icon="inline-start" />
            {followupsPanelText("refuseMore")}
          </Button>
        </Tip>
      </>
    );
  }
  const op = followup.calendar?.op ?? "create";
  return (
    <Tip side="top" text={followupsPanelText("changeTip", { calendar: calendarName(followup) })}>
      <Button onClick={() => onOpen({ id: followup.id })} size="sm" variant="outline">
        {again ? (
          <RotateCcwIcon aria-hidden="true" data-icon="inline-start" />
        ) : (
          <CalendarIcon aria-hidden="true" data-icon="inline-start" />
        )}
        {followupsPanelText(again ? "again" : "opens", { verb: calendarVerb(op) })}
      </Button>
    </Tip>
  );
}

/** A menu item that opens the answer Yes or No, or Accept or Refuse, of a follow-up `question`. */
function answerItem({
  key,
  label,
  question,
  yes,
  run,
}: {
  readonly key: string;
  readonly label: string;
  readonly question: string;
  /** Whether the item agrees (a check mark) or declines (a cross). */
  readonly yes: boolean;
  readonly run: () => void;
}): ReactNode {
  return (
    <DropdownMenuItem key={key} onClick={run}>
      {yes ? <CheckIcon aria-hidden="true" /> : <XIcon aria-hidden="true" />}
      <span className="min-w-0 truncate">
        {followupsPanelText("answerItem", { label, question })}
      </span>
    </DropdownMenuItem>
  );
}

/** The row menu's items for one follow-up the user can act on: its answers, or the calendar change. */
function followupItems(
  followup: Followup,
  act: (a: Act) => void,
  project: string,
  onOpen: (o: Opening) => void,
): ReactNode[] {
  if (followup.kind === "decision" && followup.decision !== null) {
    const question = followup.decision.question;
    return [
      answerItem({
        key: `${followup.id}-yes`,
        label: followupsPanelText("yes"),
        question,
        run: () => onOpen({ answer: "yes", id: followup.id }),
        yes: true,
      }),
      answerItem({
        key: `${followup.id}-no`,
        label: followupsPanelText("no"),
        question,
        run: () => onOpen({ answer: "no", id: followup.id }),
        yes: false,
      }),
    ];
  }
  if (followup.kind === "commitment" && followup.commitment !== null) {
    const question = followup.commitment.ask;
    return [
      answerItem({
        key: `${followup.id}-yes`,
        label: followupsPanelText("accept"),
        question,
        run: () => act(acceptFollowup(followup, project)),
        yes: true,
      }),
      answerItem({
        key: `${followup.id}-no`,
        label: followupsPanelText("refuse"),
        question,
        run: () => onOpen({ answer: "no", id: followup.id }),
        yes: false,
      }),
    ];
  }
  return [
    <DropdownMenuItem key={followup.id} onClick={() => onOpen({ id: followup.id })}>
      <CalendarIcon aria-hidden="true" />
      {followupsPanelText("opens", { verb: calendarVerb(followup.calendar?.op ?? "create") })}
    </DropdownMenuItem>,
  ];
}

/**
 * The row `⋯` menu's "Follow up" group: each follow-up the user can act on, opening the panel's dialog (`onOpen`); Accept
 * runs at once, as in the panel. Nothing when there is none.
 */
export function FollowupMenuItems({
  todo,
  onOpen,
}: {
  readonly todo: TodoListed;
  readonly onOpen: (o: Opening) => void;
}) {
  const { act, project } = usePanel();
  const now = useNowEvery(STALL_STEP_MS);
  const items = actionable(todo, now);
  const done = shownFollowups(todo).filter((followup) => offersDone(todo, followup));
  if (items.length === 0 && done.length === 0) {
    return null;
  }
  return (
    <>
      <DropdownMenuGroup>
        <DropdownMenuLabel>{followupsPanelText("followUp")}</DropdownMenuLabel>
        {items.flatMap((followup) => followupItems(followup, act, project, onOpen))}
        {done.map((followup) => (
          <DropdownMenuItem
            // i18n-ignore: a React key
            key={`${followup.id}-done`}
            onClick={() => onOpen({ answer: "done", id: followup.id })}
          >
            <SendIcon aria-hidden="true" />
            {followupsPanelText("tellDone")}
          </DropdownMenuItem>
        ))}
      </DropdownMenuGroup>
      <DropdownMenuSeparator />
    </>
  );
}

/**
 * The dialog that carries out one of the todo's follow-ups (`opening`) once the user confirms it: an answer to check and
 * send, a calendar change, or the message telling a commitment's person it is done. Nothing when it is gone.
 */
export function FollowupDialog({
  todo,
  opening,
  onClose,
}: {
  readonly todo: TodoListed;
  readonly opening: Opening;
  readonly onClose: () => void;
}) {
  const followup = shownFollowups(todo).find((shown) => shown.id === opening.id);
  if (followup === undefined) {
    return null;
  }
  const answer = opening.answer;
  return (
    <Dialog onOpenChange={(open) => (open ? null : onClose())} open>
      <DialogContent className="max-h-[calc(100dvh-2rem)] overflow-y-auto max-sm:top-0 max-sm:left-0 max-sm:max-h-dvh max-sm:max-w-none max-sm:translate-x-0 max-sm:translate-y-0 max-sm:content-start max-sm:rounded-none sm:max-w-lg">
        {followup.kind === "calendar" ? (
          <CalendarBody followup={followup} onClose={onClose} />
        ) : (
          <AnswerBody
            // i18n-ignore: an answer value
            answer={answer ?? "yes"}
            followup={followup}
            onClose={onClose}
            reply={answer === "done" ? doneReply(todo) : undefined}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}
