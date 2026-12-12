import { runningActivity } from "@overlord/core/chat/activity";
import type { ChatState } from "@overlord/core/chat/fold";

/** What the target line says of the turn: its state, its start, and what it is doing now. */
export type TurnFacts = {
  readonly busy: boolean;
  readonly stopped: boolean;
  readonly activity: string | null;
  readonly startedAt: number | null;
};

/** `2m 14s`, `45s`, `1h 3m`: a span of whole seconds, its two largest units. */
export function spanOf(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) {
    return `${s}s`;
  }
  const m = Math.floor(s / 60);
  if (m < 60) {
    return s % 60 === 0 ? `${m}m` : `${m}m ${s % 60}s`;
  }
  return m % 60 === 0 ? `${Math.floor(m / 60)}h` : `${Math.floor(m / 60)}h ${m % 60}m`;
}

/** The turn as the target line reads it; `stopped` is the session's own fact (no running process). */
export function turnOf(chat: ChatState | null, stopped: boolean): TurnFacts {
  return {
    activity: runningActivity(chat),
    busy: chat?.busy ?? false,
    startedAt: chat?.startedAt ?? null,
    stopped,
  };
}
