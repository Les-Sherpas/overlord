import { useNotAnswering } from "@overlord/core/shell/notAnswering";
import { clockTime } from "@overlord/core/time";
import { CloudOffIcon, XIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";

/** The shell's banner while overlordd is not answering. No Retry: the stream keeps reopening, and it goes at the first open. */
export function NotAnswering() {
  const silence = useNotAnswering();
  // Dismissed for this silence only: the next one, or the next visit, says it again.
  const [dismissed, setDismissed] = useState<number | null>(null);
  if (silence === null || silence.since === dismissed) {
    return null;
  }
  return (
    <div
      className="flex items-center gap-3 border-b border-warn-border bg-warn-soft px-4 py-1 text-sm text-warn"
      role="alert"
    >
      <CloudOffIcon aria-hidden="true" className="size-4 shrink-0" />
      <p className="min-w-0 flex-1 truncate">
        <span className="font-semibold">
          Overlord isn't answering (since {clockTime(silence.since)}).
        </span>{" "}
        {/* One line (DESIGN.md rule one): on a phone the why is read aloud only, at the desk it is cut to the line. */}
        <span className="max-md:sr-only">
          The page shows the last data it got. The connection to it failed: overlordd may be
          stopped, or this device offline.
        </span>
      </p>
      <Button
        aria-label="Dismiss the connection warning"
        className="shrink-0"
        onClick={() => setDismissed(silence.since)}
        size="icon-sm"
        title="Dismiss"
        variant="ghost"
      >
        <XIcon aria-hidden="true" />
      </Button>
    </div>
  );
}
