import { span } from "@overlord/core/chat/fold";
import { useNow } from "@overlord/core/now";
import { cn } from "cn";
import { MessageSquareIcon } from "lucide-react";
import { transcriptText } from "./transcript.i18n";
import type { TurnFacts } from "./turn";

/**
 * Who the message goes to, and what that agent is doing right now: `To FizzyMeitner · working · Reading Composer.tsx ·
 * 2m 14s`. The running turn's age ticks on the page's one clock; under 470px the activity and the clock drop, so the
 * line stays one row. On a phone (`phone`) the page's head already names the session and its state, and the box's
 * placeholder the recipient: the line is drawn only while a turn runs, and says only what the head cannot, what the
 * agent is doing and for how long.
 */
export function TargetLine({
  session,
  turn,
  phone = false,
}: {
  readonly session: string;
  readonly turn: TurnFacts;
  readonly phone?: boolean;
}) {
  if (phone) {
    return turn.busy ? (
      <p className="flex min-w-0 items-center gap-1.5 px-0.5 pb-1.5 font-mono text-xs text-muted-foreground">
        <span aria-hidden="true" className="size-1.5 shrink-0 rounded-[1px] bg-ok-core" />
        <span className="min-w-0 truncate">
          {turn.activity ?? transcriptText("targetThinking")}
        </span>
        <span className="shrink-0 text-subtle-foreground tabular-nums">
          <Elapsed since={turn.startedAt} />
        </span>
      </p>
    ) : null;
  }
  return (
    <p className="flex min-w-0 items-center gap-2 px-0.5 pb-1.5 font-mono text-xs text-muted-foreground">
      <span className="inline-flex min-w-0 items-center gap-1.5">
        <MessageSquareIcon aria-hidden="true" className="size-3.25 shrink-0" />
        <span className="whitespace-nowrap">{transcriptText("to")}</span>
        <span className="truncate font-semibold text-foreground">{session}</span>
      </span>
      <span className="inline-flex min-w-0 items-center gap-1.5">
        <span
          aria-hidden="true"
          className={cn(
            "size-1.5 shrink-0 rounded-[1px]",
            turn.busy ? "bg-ok-core" : "bg-subtle-foreground",
          )}
        />
        <span className="truncate">
          {transcriptText(
            turn.busy ? "targetWorking" : turn.stopped ? "targetStopped" : "targetBetween",
          )}
        </span>
        {turn.busy ? (
          <>
            <span aria-hidden="true" className="text-subtle-foreground">
              ·
            </span>
            <span className="truncate @max-[540px]:hidden">
              {turn.activity ?? transcriptText("targetThinking")}
            </span>
            <span className="shrink-0 text-subtle-foreground tabular-nums @max-[540px]:hidden">
              <Elapsed since={turn.startedAt} />
            </span>
          </>
        ) : null}
      </span>
      <span className="flex-1" />
    </p>
  );
}

/** The running turn's age, ticking on the page's one clock; nothing while the start is unknown. */
function Elapsed({ since }: { readonly since: number | null }) {
  const now = useNow();
  return since === null ? null : span(now - since);
}
