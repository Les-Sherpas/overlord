import type { Sent } from "@overlord/core/chat/outbox";
import { cn } from "cn";
import { Button } from "@/components/ui/button";
import { composerText } from "./composer.i18n";
import { Message } from "./Message";

/**
 * A message of the user's the agent has not echoed yet: their bubble at once, dimmed while it goes, and once the send is
 * refused, why, with the means to send it again or drop it.
 */
export function Unsent({
  dismiss,
  resend,
  sent,
  session,
}: {
  readonly dismiss: (cid: string) => void;
  readonly resend: (cid: string) => void;
  readonly sent: Sent;
  readonly session: string;
}) {
  const failed = sent.status === "failed";
  return (
    <div className="flex min-w-0 flex-col items-end gap-1" data-sent={sent.status}>
      <div className={cn("w-full transition-opacity", failed ? "" : "opacity-60")}>
        <Message entry={sent.entry} session={session} />
      </div>
      {failed ? (
        <p
          className="flex flex-wrap items-center justify-end gap-2 text-(length:--chat-meta) text-destructive"
          role="alert"
        >
          <span>{composerText("notSent", { error: sent.error ?? "" })}</span>
          <Button onClick={() => resend(sent.cid)} size="xs" variant="outline">
            {composerText("retry")}
          </Button>
          <Button onClick={() => dismiss(sent.cid)} size="xs" variant="ghost">
            {composerText("dismiss")}
          </Button>
        </p>
      ) : (
        <span className="sr-only" role="status">
          {composerText("sendingSr")}
        </span>
      )}
    </div>
  );
}
