import { useCompactSession } from "@overlord/api/chat/writes";
import { useCompact } from "@overlord/core/chat/useCompact";
import type { ContextTone } from "@overlord/core/usage/context";
import { useContextReading } from "@overlord/core/usage/useContextReading";
import { ShrinkIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { Spinner } from "@/components/atoms/Spinner";
import { postFailure, postNotice } from "@/lib/notify";
import { CompactDialog } from "./CompactDialog";

/** Each tone of the share, as its text colour. */
export const CONTEXT_CLASS: Record<ContextTone, string> = {
  destructive: "text-destructive",
  ok: "text-ok",
  warn: "text-warn",
};

/**
 * How much of `session`'s context window its session fills, in the footer strip: the share in a tone (never the only
 * signal: the text and the accessible name carry it), and a Summarise button that compacts the conversation as
 * `/compact` does, after the same yes. Nothing while the session has no running session or the agent reports no usage: unknown
 * is not 0%. The button waits while a turn or a compaction runs.
 */
export function ContextMeter({
  session,
  project,
}: {
  readonly session: string;
  readonly project: string;
}) {
  const reading = useContextReading(session, project);
  const compact = useCompactSession(session, project);
  const compacting = useCompact(
    compact,
    (error) => {
      if (error !== null) {
        postFailure("Couldn't summarise the conversation", error, { area: "Chat", session });
      }
    },
    () =>
      postNotice({
        area: "Chat",
        kind: "success",
        session,
        title: `${session}'s conversation is summarised`,
      }),
  );
  if (reading === null) {
    return null;
  }
  const { percent, tone } = reading;
  const busy = compacting.compacting || reading.compacting;
  const unavailable = busy || reading.working;
  const pending = busy ? "Summarising…" : "Summarise";
  return (
    <div className="flex h-full min-w-0 shrink-0 items-center gap-1.5 whitespace-nowrap px-2">
      <span
        className={`tabular-nums font-semibold ${CONTEXT_CLASS[tone]}`}
        data-tone={tone}
        role="status"
      >
        <span aria-hidden="true">{percent}%</span>
        <span className="sr-only">
          Context {percent}% used, {session}
        </span>
      </span>
      <span className="truncate">context · {session}</span>
      <Button
        aria-label={`${pending} ${session}'s conversation`}
        className="h-5 gap-1 px-1.5 text-xs"
        disabled={unavailable}
        onClick={() => compacting.setAsk("")}
        size="dense"
        variant="ghost"
      >
        {busy ? (
          <Spinner aria-hidden="true" className="size-3.5" />
        ) : (
          <ShrinkIcon aria-hidden="true" className="size-3.5" />
        )}
        <span>{pending}</span>
      </Button>
      <CompactDialog session={session} compact={compacting} />
    </div>
  );
}
