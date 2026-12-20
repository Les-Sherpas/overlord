import { useNowEvery } from "@overlord/core/now";
import { clockTime, LOCALE } from "@overlord/core/time";
import { cn } from "cn";
import { Tip } from "@/components/atoms/Tooltip";

/** How often a drawn time checks whether its day is still today. */
const DAY_CHECK_MS = 60_000;

/** When a message was said, read at `now`: the time, the day before it when that is not today, and both in full. */
function said(
  at: number,
  now: number,
): { readonly day: string | null; readonly time: string; readonly full: string } {
  const when = new Date(at);
  const today = when.toDateString() === new Date(now).toDateString();
  return {
    day: today ? null : when.toLocaleDateString(LOCALE, { day: "numeric", month: "short" }),
    full: when.toLocaleString(LOCALE),
    time: clockTime(at),
  };
}

/**
 * When it was said, as a `<time>`: the time today, the date and time before today; the full date and time on hover.
 * The date is its own `data-day` part, which a narrow event line keeps for its opened row (the chat's `EventLine`).
 */
export function When({ at, className }: { readonly at: number; readonly className?: string }) {
  // The step's start, not its rounded-up end: a step ahead, in a day's last minute today's messages would read as dated.
  const now = useNowEvery(DAY_CHECK_MS) - DAY_CHECK_MS;
  const time = said(at, now);
  return (
    <Tip text={time.full}>
      <time
        className={cn("shrink-0 text-(length:--chat-micro) tabular-nums", className)}
        dateTime={new Date(at).toISOString()}
      >
        {time.day === null ? null : <span data-day="">{time.day} </span>}
        {time.time}
      </time>
    </Tip>
  );
}
