import type { ScheduleState } from "@overlord/core/schedules/rows";
import { StateTag } from "@/components/molecules/StateTag";

/** A state as the row's tag says it. */
export function stateWord(state: string): string {
  return state === "to-enable" ? "to enable" : state;
}

const STATE_TONES: Readonly<Record<ScheduleState, "ok" | "ghost" | "info">> = {
  on: "ok",
  paused: "ghost",
  "to-enable": "info",
};

/** A row's state as a bracketed tag: `[on]` ok, `[paused]` quiet, `[to enable]` info for an agent's proposal. */
export function ScheduleStateTag({ state }: { readonly state: ScheduleState }) {
  return <StateTag look="bracket" tone={STATE_TONES[state]} word={stateWord(state)} />;
}
