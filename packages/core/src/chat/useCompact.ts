import { messageOf } from "@overlord/api/errors";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

export type Compact = {
  /** The instructions of a `/compact` waiting on the user's yes; null when none is asked. */
  readonly ask: string | null;
  readonly setAsk: (ask: string | null) => void;
  /** The user said yes: the asked compaction runs. */
  readonly confirm: () => void;
  readonly compacting: boolean;
};

/** A `/compact` asked, confirmed, then run through `compact`; a failure goes to `report`, a success to `onCompacted`. */
export function useCompact(
  compact: (instructions: string) => Promise<unknown>,
  report: (error: string | null) => void,
  onCompacted: () => void,
): Compact {
  const [ask, setAsk] = useState<string | null>(null);
  const run = useMutation({
    mutationFn: (instructions: string) => compact(instructions),
    onError: (thrown) => report(messageOf(thrown)),
    onSuccess: onCompacted,
  });
  return {
    ask,
    compacting: run.isPending,
    confirm: () => {
      const instructions = ask ?? "";
      setAsk(null);
      run.mutate(instructions);
    },
    setAsk,
  };
}
