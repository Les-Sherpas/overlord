import { runningActivity } from "@overlord/core/chat/activity";
import type { ChatState } from "@overlord/core/chat/fold";

/** What the target line says of the turn: its state, its start, and what it is doing now. */
export type TurnFacts = {
  readonly busy: boolean;
  readonly stopped: boolean;
  readonly activity: string | null;
  readonly startedAt: number | null;
};

/** The turn as the target line reads it; `stopped` is the session's own fact (no running process). */
export function turnOf(chat: ChatState | null, stopped: boolean): TurnFacts {
  return {
    activity: runningActivity(chat),
    busy: chat?.busy ?? false,
    startedAt: chat?.startedAt ?? null,
    stopped,
  };
}
