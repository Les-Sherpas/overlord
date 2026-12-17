import type { ModelOverrideView, ProcessEntry } from "@overlord/api/client/types.gen";
import { processRowsText } from "./rows.i18n";

export type Load = ProcessEntry["load"];
/** The loads in the order the table ranks them. */
export const LOADS: readonly Load[] = ["none", "light", "medium", "heavy"];
export function loadWord(load: Load): string {
  switch (load) {
    case "heavy":
      return processRowsText("loadHeavy");
    case "light":
      return processRowsText("loadLight");
    case "medium":
      return processRowsText("loadMedium");
    case "none":
      return processRowsText("loadNone");
  }
}

/** The groups of the table, in the order it ranks them. */
export const STATES = ["running", "queued", "service", "untracked"] as const;
export type State = (typeof STATES)[number];
export function stateLabel(state: State): string {
  switch (state) {
    case "queued":
      return processRowsText("stateQueued");
    case "running":
      return processRowsText("stateRunning");
    case "service":
      return processRowsText("stateService");
    case "untracked":
      return processRowsText("stateUntracked");
  }
}

export function isState(value: string): value is State {
  return (STATES as readonly string[]).includes(value);
}

/** The group a row sits in: services and untracked rows apart, then what runs, then the queue. */
export function stateOf(r: ProcessEntry): State {
  if (r.service) {
    return "service";
  }
  if (r.untrackedBy !== null) {
    return "untracked";
  }
  return r.running ? "running" : "queued";
}

/** Why the load is what it is: the rank that set it, else an estimate from the command and how far its repository's measuring got. */
export function loadWhy(r: ProcessEntry): string {
  if (r.loadBy !== null) {
    return `${r.loadBy.name} (${r.loadBy.file}): ${r.loadBy.why}`;
  }
  if (r.footprint?.status === "pending") {
    return processRowsText("estimatedPending");
  }
  if (r.footprint?.status === "failed") {
    return processRowsText("estimatedFailed", { error: r.footprint.error });
  }
  return processRowsText("estimated");
}

/** Whether the load is a guess for want of a measurement: this repository's commands could not be measured. */
export function loadIsEstimate(r: Pick<ProcessEntry, "footprint" | "loadBy">): boolean {
  return r.loadBy === null && r.footprint?.status === "failed";
}

/** Why a session is on the provider fallback, in a line: the model, the reason, and that its own model comes back. */
export function fallbackWhy(f: Pick<ModelOverrideView, "model" | "reason" | "back">): string {
  return processRowsText("fallbackWhy", { back: f.back, model: f.model, reason: f.reason });
}
