import { useCompactSession } from "@overlord/api/chat/writes";
import { useCompact } from "@overlord/core/chat/useCompact";
import type { ContextTone } from "@overlord/core/usage/context";
import { useContextReading } from "@overlord/core/usage/useContextReading";
import { GaugeIcon, LoaderCircleIcon, ShrinkIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { postFailure, postNotice } from "@/lib/notify";
import { CompactDialog } from "./CompactDialog";
import { usageText } from "./usage.i18n";

const CONTEXT_CLASS: Record<ContextTone, string> = {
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
        postFailure(usageText("compactFailed"), error, { area: usageText("chatArea"), session });
      }
    },
    () =>
      postNotice({
        area: usageText("chatArea"),
        kind: "success",
        session,
        title: usageText("compacted", { session }),
      }),
  );
  if (reading === null) {
    return null;
  }
  const { percent, tone } = reading;
  const busy = compacting.compacting || reading.compacting;
  const unavailable = busy || reading.working;
  const pending = usageText(busy ? "summarising" : "summarise");
  return (
    <div className="flex h-full min-w-0 shrink-0 items-center gap-1.5 whitespace-nowrap px-2">
      <span
        className={`tabular-nums font-semibold ${CONTEXT_CLASS[tone]}`}
        data-tone={tone}
        role="status"
      >
        <span aria-hidden="true">{percent}%</span>
        <span className="sr-only">{usageText("contextUsed", { percent, session })}</span>
      </span>
      <span className="truncate">{usageText("contextSession", { session })}</span>
      <Button
        aria-label={usageText(busy ? "summarisingConversation" : "summariseConversation", {
          session,
        })}
        className="h-5 gap-1 px-1.5 text-xs"
        disabled={unavailable}
        onClick={() => compacting.setAsk("")}
        size="sm"
        variant="ghost"
      >
        {busy ? (
          <LoaderCircleIcon aria-hidden="true" className="size-3.5 animate-spin" />
        ) : (
          <ShrinkIcon aria-hidden="true" className="size-3.5" />
        )}
        <span>{pending}</span>
      </Button>
      <CompactDialog session={session} compact={compacting} />
    </div>
  );
}

/**
 * The same share where a phone shows it, which has no strip: in the chat's composer row, the share in its tone and the
 * word, no button (the composer's tools menu summarises). In a row under 430px the word is only spoken, so the share
 * leaves Send its room. Nothing while it is unknown.
 */
export function ContextGauge({
  session,
  project,
}: {
  readonly session: string;
  readonly project: string;
}) {
  const reading = useContextReading(session, project);
  if (reading === null) {
    return null;
  }
  const { percent, tone } = reading;
  return (
    <span
      className="flex shrink-0 items-center gap-1 whitespace-nowrap text-xs text-muted-foreground"
      role="status"
    >
      <GaugeIcon aria-hidden="true" className="size-3" />
      <span className={`tabular-nums font-semibold ${CONTEXT_CLASS[tone]}`} data-tone={tone}>
        {percent}%
      </span>{" "}
      <span className="@max-[495px]:sr-only">{usageText("context")}</span>
    </span>
  );
}
