import { useNotAnswering } from "@overlord/core/shell/notAnswering";
import { clockTime } from "@overlord/core/time";
import { CloudOffIcon } from "lucide-react";
import { useState } from "react";
import { Banner } from "@/components/molecules/Banner";

/** The shell's banner while overlordd is not answering. No Retry: the stream keeps reopening, and it goes at the first open. */
export function NotAnswering() {
  const silence = useNotAnswering();
  // Dismissed for this silence only: the next one, or the next visit, says it again.
  const [dismissed, setDismissed] = useState<number | null>(null);
  if (silence === null || silence.since === dismissed) {
    return null;
  }
  return (
    <Banner
      detail=" The page shows the last data it got. The connection to it failed: overlordd may be stopped, or this device offline."
      dismissLabel="Dismiss the connection warning"
      icon={CloudOffIcon}
      lead={`Overlord isn't answering (since ${clockTime(silence.since)}).`}
      onDismiss={() => setDismissed(silence.since)}
      tone="warn"
    />
  );
}
