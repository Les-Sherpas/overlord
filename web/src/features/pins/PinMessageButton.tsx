import { usePinMessage } from "@overlord/core/chat/useMessagePins";
import { cn } from "cn";
import { LoaderCircleIcon, PinIcon, PinOffIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { useDockOrNull } from "@/features/dock/DockProvider";

/**
 * A message's pin toggle, beside its cite button: pins the message as the panel reads it, or unpins it. Drawn only in
 * the dock's workspace; hidden until the message is hovered, as the cite button is.
 */
export function PinMessageButton({
  session,
  entryKey,
  author,
  at,
  text,
  lensId,
  className,
}: {
  readonly session: string;
  readonly entryKey: string;
  readonly author: string;
  readonly at: number | null;
  readonly text: string;
  readonly lensId?: string | undefined;
  readonly className?: string | undefined;
}) {
  const dock = useDockOrNull();
  return dock === null ? null : (
    <PinToggle
      author={author}
      at={at}
      className={className}
      entryKey={entryKey}
      project={dock.project}
      session={session}
      text={text}
      lensId={lensId}
    />
  );
}

function PinToggle({
  session,
  entryKey,
  author,
  at,
  text,
  lensId,
  className,
  project,
}: {
  readonly session: string;
  readonly entryKey: string;
  readonly author: string;
  readonly at: number | null;
  readonly text: string;
  readonly lensId?: string | undefined;
  readonly className?: string | undefined;
  readonly project: string;
}) {
  const { pinOf, pin, isPinning, unpin } = usePinMessage(project);
  const pinned = pinOf(session, entryKey);
  const label = isPinning
    ? "Pinning this message"
    : pinned === undefined
      ? "Pin this message"
      : "Unpin this message";
  return (
    <Button
      aria-busy={isPinning}
      aria-label={label}
      aria-pressed={pinned !== undefined}
      className={cn(
        pinned === undefined && !isPinning
          ? "opacity-0 group-focus-within/msg:opacity-100 group-hover/msg:opacity-100 pointer-coarse:hidden"
          : "text-primary",
        className,
      )}
      disabled={isPinning}
      onClick={() =>
        pinned === undefined
          ? pin({
              author,
              entry_key: entryKey,
              lens_id: lensId ?? null,
              said_ts: at,
              session,
              text,
            })
          : unpin(pinned.id)
      }
      size="inline"
      iconOnly
      title={label}
      variant="outline"
    >
      {isPinning ? (
        <LoaderCircleIcon className="motion-safe:animate-spin" />
      ) : pinned === undefined ? (
        <PinIcon />
      ) : (
        <PinOffIcon />
      )}
    </Button>
  );
}
