import type { ProcessEntry } from "@overlord/api/client/types.gen";

export type Load = ProcessEntry["load"];
/** The loads in the order the table ranks them. */
export const LOADS: readonly Load[] = ["none", "light", "medium", "heavy"];
export const LOAD_WORD: Readonly<Record<Load, string>> = {
  heavy: "Heavy",
  light: "Light",
  medium: "Medium",
  none: "None",
};

/** The groups of the table, in the order it ranks them. */
export const STATES = ["running", "queued", "service", "untracked"] as const;
export type State = (typeof STATES)[number];
export const STATE_LABELS: Readonly<Record<State, string>> = {
  queued: "Queued",
  running: "Running",
  service: "Services",
  untracked: "Untracked",
};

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

/** Why the load is what it is: the rank that set it, else the launcher and where the repository's ranking stands. */
export function loadWhy(r: ProcessEntry): string {
  if (r.loadBy !== null) {
    return `${r.loadBy.name} (${r.loadBy.file}): ${r.loadBy.why}`;
  }
  const launcher = "From the command's launcher";
  if (r.footprint?.status === "pending") {
    return `${launcher}; this repository's commands are being ranked`;
  }
  if (r.footprint?.status === "failed") {
    return `${launcher}; ranking this repository's commands failed: ${r.footprint.error}`;
  }
  return launcher;
}
