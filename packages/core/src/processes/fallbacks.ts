import type { ModelOverrideView, Snapshot } from "@overlord/api/client/types.gen";

/** The sessions on the provider fallback right now, by name; none before the snapshot is read. */
export function fallbacksOf(
  snapshot: Snapshot | undefined,
): ReadonlyMap<string, ModelOverrideView> {
  const sessions = snapshot?.table.sessions ?? [];
  return new Map(
    sessions.flatMap((s) => (s.fallback === null ? [] : [[s.name, s.fallback] as const])),
  );
}
