import type { Followup, TodoListed } from "@overlord/api/client/types.gen";
import {
  acceptFollowup,
  actionable,
  CALENDAR_VERB,
  type Opening,
  offersDone,
  STALL_STEP_MS,
  shownFollowups,
} from "@overlord/core/inbox/followups";
import { useNowEvery } from "@overlord/core/now";
import type { Act } from "@overlord/core/panel/actions";
import { usePanel } from "@overlord/core/panel/context";
import { CalendarIcon, CheckIcon, SendIcon, XIcon } from "lucide-react";
import type { ReactNode } from "react";
import {
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
} from "@/components/atoms/DropdownMenu";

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
        {label}: {question}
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
        label: "Yes",
        question,
        run: () => onOpen({ answer: "yes", id: followup.id }),
        yes: true,
      }),
      answerItem({
        key: `${followup.id}-no`,
        label: "No",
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
        label: "Accept",
        question,
        run: () => act(acceptFollowup(followup, project)),
        yes: true,
      }),
      answerItem({
        key: `${followup.id}-no`,
        label: "Refuse",
        question,
        run: () => onOpen({ answer: "no", id: followup.id }),
        yes: false,
      }),
    ];
  }
  return [
    <DropdownMenuItem key={followup.id} onClick={() => onOpen({ id: followup.id })}>
      <CalendarIcon aria-hidden="true" />
      {CALENDAR_VERB[followup.calendar?.op ?? "create"]}…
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
        <DropdownMenuLabel>Follow up</DropdownMenuLabel>
        {items.flatMap((followup) => followupItems(followup, act, project, onOpen))}
        {done.map((followup) => (
          <DropdownMenuItem
            key={`${followup.id}-done`}
            onClick={() => onOpen({ answer: "done", id: followup.id })}
          >
            <SendIcon aria-hidden="true" />
            Tell them it's done…
          </DropdownMenuItem>
        ))}
      </DropdownMenuGroup>
      <DropdownMenuSeparator />
    </>
  );
}
