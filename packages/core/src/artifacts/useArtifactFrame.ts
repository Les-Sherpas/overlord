import {
  artifactFrameQuery,
  artifactsQuery,
  frameArtifact,
  frameKey,
  setArtifactFrame,
} from "@overlord/api/artifacts/api";
import { platform } from "@overlord/api/platform";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffectEvent, useLayoutEffect } from "react";
import type { Scheme } from "./kit/messages";

/**
 * How often a visible viewer frames an open artifact again: overlordd watches an artifact's file only while it was
 * framed in the last two minutes (`crates/overlord/src/lavish/watch.rs`).
 */
export const KEEP_ALIVE_MS = 60_000;

/**
 * A keep-alive answered after this long without an answer follows a lapse (a hidden tab, a sleeping laptop): overlordd
 * stopped watching and forgot the file's last change, so the page on show may be stale and the fresh frame replaces it.
 */
export const LAPSE_MS = 100_000;

/**
 * Artifact `id`'s frame, once the app's scheme is known. The first frame shows; the change stream's `artifact:<id>` (the
 * file changed) makes it stale and the next one replaces it, a new `src`. While the artifact is open (its list row's
 * state, else its frame's) and the page visible, a frame is asked for every `KEEP_ALIVE_MS` and when the page becomes
 * visible again, only to keep overlordd watching: its answer is not shown, since each frame is a new lavish load (a new
 * token and revision) whether or not the file changed, unless a lapse came before it (`LAPSE_MS`). Closing the Artifacts
 * tab drops the frame (`gcTime: 0`), so reopening asks for a fresh one; a tab the dock merely hides stays mounted, and
 * its frame stays kept alive.
 */
export function useArtifactFrame(project: string, id: string, scheme: Scheme | undefined) {
  const queryClient = useQueryClient();
  const read = useQuery(artifactFrameQuery(project, id, scheme));
  const listed = useQuery(artifactsQuery(project)).data?.find((a) => a.id === id)?.state;
  const state = listed ?? read.data?.state ?? null;
  const watching = state === "open" && scheme !== undefined;
  const currentScheme = useEffectEvent(() => scheme);
  useLayoutEffect(() => {
    if (!watching) {
      return;
    }
    const queryKey = frameKey(project, id);
    const cache = queryClient.getQueryCache();
    let active = true;
    let asking = false;
    let answeredAt = 0;
    const renew = async (): Promise<void> => {
      if (!active || asking || platform().visibility.isHidden()) {
        return;
      }
      const scheme = currentScheme();
      const query = cache.find({ queryKey });
      if (scheme === undefined || query === undefined) {
        return;
      }
      const { dataUpdatedAt, dataUpdateCount } = query.state;
      const lapsed = Date.now() - Math.max(answeredAt, dataUpdatedAt) > LAPSE_MS;
      asking = true;
      try {
        const fresh = await frameArtifact(project, id, scheme);
        // Renewals belong to this mount and may not replace an intervening frame or recover a lapse in the old theme.
        if (
          !active ||
          cache.find({ queryKey }) !== query ||
          query.state.dataUpdateCount !== dataUpdateCount ||
          (lapsed && currentScheme() !== scheme)
        ) {
          return;
        }
        if (lapsed) {
          setArtifactFrame(queryClient, project, id, fresh);
        }
        answeredAt = Date.now();
      } catch {
        // A missed keep-alive costs nothing the next one does not make up.
      } finally {
        asking = false;
      }
    };
    const keepAlive = () => void renew();
    const timer = setInterval(keepAlive, KEEP_ALIVE_MS);
    const unsubscribe = platform().visibility.subscribe(keepAlive);
    return () => {
      active = false;
      clearInterval(timer);
      unsubscribe();
    };
  }, [id, project, queryClient, watching]);
  return {
    error: read.error,
    frame: read.data,
    retry: () => void read.refetch(),
    state,
  };
}
