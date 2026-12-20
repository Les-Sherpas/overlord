import type { Todo } from "@overlord/api/client/types.gen";
import { agedFrom, ageTitle, askedWord, dateTime, dueOf } from "@overlord/core/inbox/todoAge";
import { agoOrDay, msOf, spanShort } from "@overlord/core/time";
import { Age } from "@/components/atoms/Age";
import { Badge } from "@/components/atoms/Badge";
import { Tip } from "@/components/atoms/Tooltip";
import { useIsMobile } from "@/lib/useIsMobile";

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
    <Age
      at={from}
      className="text-xs text-muted-foreground"
      label={
        verb ? (todo.cited_ts === null ? `added ${since}` : `${askedWord(todo)} ${since}`) : since
      }
      now={now}
      title={title}
    />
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
    <Tip text={dueTitle}>
      <span className="text-xs text-foreground tabular-nums">{due.text}</span>
    </Tip>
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
