/** The model a new workspace's main session starts on, out of OMP's listing. */
import type { Preflight } from "@overlord/api/client/types.gen";

/** Where Mimic answers on this Mac: what the address field offers first. */
export const MIMIC_DEFAULT_URL = "http://localhost:8787";

/** The provider's automatic routing option, labelled simply Mimic in the create summary. */
export const MIMIC_AUTO = "mimic/auto";

/** Whether the host check named `id` passes; false when the preflight did not list it. */
export function passes(p: Preflight, id: "session-host" | "models"): boolean {
  return p.checks.find((c) => c.id === id)?.ok === true;
}

/** Use the picked model if it is still available, otherwise the first available model in OMP's order. */
export function modelFor(
  p: Preflight | undefined,
  listed: readonly string[] | undefined,
  picked: string | null,
): string | null {
  if (p === undefined || !passes(p, "models")) {
    return null;
  }
  return picked !== null && listed?.includes(picked) ? picked : (listed?.[0] ?? null);
}
