import { revealArtifact } from "@overlord/core/artifacts/reveal";
import { useMemo } from "react";
import { useDockOrNull } from "@/features/dock/DockProvider";

/**
 * How a sent citation's chip opens its artifact at the cited part: the dock's `openArtifact`, then a request to show
 * it. Null outside the shell (a story, a test of one message), where there is no dock to open it in.
 */
export function useArtifactOpener(): ((id: string, selector: string) => void) | null {
  const openArtifact = useDockOrNull()?.openArtifact;
  return useMemo(
    () =>
      openArtifact === undefined
        ? null
        : (id: string, selector: string) => {
            openArtifact(id);
            revealArtifact(id, selector);
          },
    [openArtifact],
  );
}
