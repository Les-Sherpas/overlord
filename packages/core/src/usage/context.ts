export type ContextTone = "ok" | "warn" | "destructive";

/** From this share used the meter warns: half the window is gone. */
const CONTEXT_WARN_PCT = 50;
/** From this share used it is destructive: the agent's own auto-compaction is near (overlord cannot read its threshold). */
const CONTEXT_DANGER_PCT = 80;

/** The tone of a context `percent`: below 50 ok, from 50 to 80 warn, above 80 destructive. */
export function contextTone(percent: number): ContextTone {
  if (percent > CONTEXT_DANGER_PCT) {
    return "destructive";
  }
  return percent >= CONTEXT_WARN_PCT ? "warn" : "ok";
}
