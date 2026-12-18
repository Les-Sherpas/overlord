import { useContextReading } from "@overlord/core/usage/useContextReading";
import { GaugeIcon } from "lucide-react";
import { CONTEXT_CLASS } from "./ContextMeter";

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
      <span className="@max-composer-tight:sr-only">context</span>
    </span>
  );
}
