/** The model a new workspace's main session starts on, out of what Mimic lists. */
import type { Preflight } from "@overlord/api/client/types.gen";
import { levelOf } from "../models";

/** Where Mimic answers on this Mac: what the address field offers first. */
export const MIMIC_DEFAULT_URL = "http://localhost:8787";

/** Mimic's balanced routing: the model a workspace starts on when Mimic lists it. */
export const MIMIC_AUTO = "mimic/auto";

/** The model offered first when Mimic lists no `auto`. */
const PREFERRED = "claude-opus-5-5";

/** The thinking level a workspace starts on when it is given a model of its own. */
const LEVEL = "medium";

/** Whether the host check named `id` passes; false when the preflight did not list it. */
export function passes(p: Preflight, id: "session-host" | "models"): boolean {
  return p.checks.find((c) => c.id === id)?.ok === true;
}

/** The listed model a workspace starts on unless another is picked: `mimic/auto`, else Opus, else the first. */
function preferredModel(listed: readonly string[] | undefined): string | null {
  if (listed?.includes(MIMIC_AUTO) === true) {
    return MIMIC_AUTO;
  }
  return listed?.find((m) => m.includes(PREFERRED)) ?? listed?.[0] ?? null;
}

/** The model a create starts the main session on, or null while there is none: the picked model if listed, else the preferred one. */
export function modelFor(
  p: Preflight | undefined,
  listed: readonly string[] | undefined,
  picked: string | null,
): string | null {
  if (p === undefined || !passes(p, "models")) {
    return null;
  }
  return picked !== null && listed?.includes(picked) ? picked : preferredModel(listed);
}

/** The model as `create` takes it: `mimic/auto` as it is, any other with the level a workspace starts on. */
export function selectorOf(model: string): string {
  return model === MIMIC_AUTO || levelOf(model) !== "" ? model : `${model}:${LEVEL}`;
}
