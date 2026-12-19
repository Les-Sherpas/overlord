import type { AutoMerge, SlotRow } from "@overlord/api/client/types.gen";
import { ago, instant } from "../time";

/** The slots merging into one branch as the board shows them: `o/r#main` and its slots in calling order. */
export type SlotQueue = {
  readonly target: string;
  readonly slots: readonly SlotRow[];
};

/** What `merge.auto-merge` means for the queue, in a line: who decides that a ready slot is called. */
export function autoMergeLine(mode: AutoMerge): string {
  switch (mode) {
    case "yes":
      return "Auto-merge is yes: the orchestrator calls a ready slot.";
    case "no":
      return "Auto-merge is no: every ready slot waits for you.";
    case "ask":
      return "Auto-merge is ask: the orchestrator asks you before it calls each slot.";
    case "deploys-ask":
      return "Auto-merge is deploys-ask: the orchestrator calls a ready slot, but asks you first on a repository whose merge deploys.";
    default:
      return mode satisfies never;
  }
}

/** One slot as a board row reads: the order number, whose it is, where it stands and when it matters. */
export type SlotEntry = {
  /** The order number the session is called by: `#452`. */
  readonly number: string;
  /** The pull request it will merge, `o/r#12`, or that none is attached yet. */
  readonly target: string;
  /** The session holding it and the ticket it orders for, `Ann · fix-login`; the ticket alone with no session. */
  readonly owner: string;
  readonly state: SlotRow["state"];
  /** Its session holds it back (`merge update --hold`): overlordd never marks it ready; the reason is in `waiting`. */
  readonly held: boolean;
  /** Its turn in its queue's calling order (`1st`), or why it is out of it. */
  readonly place: string;
  /** The call deadline while called, how long ago it expired, else the estimate; "" for none. */
  readonly clock: string;
  /** What it waits for, when the plan says. */
  readonly waiting: string;
  /** Its pull request's base when that is not the repository's default branch (`release, not main`); "" otherwise. */
  readonly offDefault: string;
};

const ORDINAL_SUFFIXES = new Map([
  [1, "st"],
  [2, "nd"],
  [3, "rd"],
]);

/** `1st`, `2nd`, `11th`, `22nd`. */
export function ordinal(n: number): string {
  const teen = n % 100 >= 11 && n % 100 <= 13;
  return `${n}${teen ? "th" : (ORDINAL_SUFFIXES.get(n % 10) ?? "th")}`;
}

/** The slots grouped by repository and base, by name, each group's slots by position in its calling order, those out of it last. */
export function slotQueues(slots: readonly SlotRow[]): SlotQueue[] {
  const byTarget = new Map<string, SlotRow[]>();
  for (const slot of slots) {
    const target = `${slot.repo}#${slot.base}`;
    byTarget.set(target, [...(byTarget.get(target) ?? []), slot]);
  }
  return [...byTarget.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([target, queued]) => ({
      slots: queued.toSorted(
        (a, b) =>
          (a.position ?? Number.POSITIVE_INFINITY) - (b.position ?? Number.POSITIVE_INFINITY) ||
          a.slot - b.slot,
      ),
      target,
    }));
}

function clockOf(slot: SlotRow, now: number): string {
  if (slot.state === "called") {
    const deadline = ago(slot.expires, now);
    return deadline === "" ? "" : `due ${deadline}`;
  }
  if (slot.state === "expired") {
    const lapsed = ago(slot.expires, now);
    return lapsed === "" ? "" : `expired ${lapsed}`;
  }
  return slot.eta_minutes === null ? "" : `ETA ${slot.eta_minutes}m`;
}

/** A board row's words for `slot` at `now`. */
export function slotEntry(slot: SlotRow, now: number): SlotEntry {
  const called = slot.state === "called" && instant(slot.expires) !== null;
  return {
    clock: clockOf(slot, now),
    held: slot.hold !== null,
    number: `#${slot.slot}`,
    offDefault: slot.off_default ? `${slot.base}, not ${slot.default_base}` : "",
    owner: slot.session === "" ? slot.slug : `${slot.session} · ${slot.slug}`,
    place: slot.position === null ? "—" : called ? "now" : ordinal(slot.position),
    state: slot.state,
    target: slot.pr === null ? "no PR yet" : `${slot.repo}#${slot.pr}`,
    waiting: slot.waiting,
  };
}

/** A carried slot's line under its train: `#452 · PR #11 in merge train #20 (live)`, or landed with its commit. */
export function carriageLine(t: SlotRow): string {
  const pr = t.pr === null ? "no PR yet" : `PR #${t.pr}`;
  if (t.landed !== null) {
    const via = t.landed.train === null ? "its train" : `#${t.landed.train}`;
    return `#${t.slot} · ${pr} landed in ${via} as ${t.landed.sha.slice(0, 7)}`;
  }
  const train = t.carried_by === null ? "" : ` #${t.carried_by}`;
  return `#${t.slot} · ${pr} in merge train${train} (${t.train_state ?? "assembling"})`;
}
