import { messageOf } from "@overlord/api/errors";
import { panelActionsText } from "./actions.i18n";

/**
 * One panel action: what its toast calls it once done, and the call that does it (it throws on a refusal).
 * `pending` names it while in flight when the done label would claim too much; `inline` is set by a caller that
 * shows the refusal itself, so no toast repeats it. `failed` names the action and what it acts on for a refusal's
 * toast ("pause merge-guard"); `undo`, when set, is offered on the done toast, which then stays until dismissed, or
 * for `undoFor` ms when set (a one-row change undone at once or not at all, whose toasts would otherwise pile up).
 * `outcome`, for an action only `run` knows the result of (a bulk action some of whose calls were refused), gives the
 * done toast's words and Undo in place of `label` and `undo`, read once `run` has settled.
 */
export type Act = {
  readonly label: string;
  readonly pending?: string;
  readonly inline?: true;
  readonly failed?: string;
  readonly undo?: Act;
  readonly undoFor?: number;
  readonly outcome?: () => { readonly label: string; readonly undo?: Act };
  readonly run: () => Promise<unknown>;
};

/** The words an action's status shows while it runs. */
export function pendingText(a: Act): string {
  return a.pending ?? `${a.label}…`;
}

/** The words a refusal shows: overlordd's reason, after what was refused when the action names it. */
export function refusalText(a: Act, error: unknown): string {
  const reason = messageOf(error);
  return a.failed === undefined
    ? reason
    : panelActionsText("refused", { action: a.failed, reason });
}

/**
 * How an action's success reads: its words, and its Undo with how long the status stays (ms) when it can be undone.
 * An outcome that can be undone (a bulk change, its refusals named) stays until dismissed unless the action says how
 * long: the Undo, and why some were refused, never time out before a slower reader gets to them.
 */
export function doneOf(a: Act): {
  readonly label: string;
  readonly undo?: { readonly act: Act; readonly duration: number };
} {
  const done = a.outcome?.() ?? a;
  return done.undo === undefined
    ? { label: done.label }
    : {
        label: done.label,
        undo: { act: done.undo, duration: a.undoFor ?? Number.POSITIVE_INFINITY },
      };
}
