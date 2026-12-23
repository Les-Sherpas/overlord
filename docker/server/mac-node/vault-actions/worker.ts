import {
  type ActionRequest,
  parseActionRequest,
  type Receipt,
  type Refusal,
  receipt,
} from "./contract.ts";
import type { JournalOperation, MutationKey, VaultJournal } from "./journal.ts";
import {
  type NativeApprovals,
  type NativeCaller,
  type NativeLease,
  type NativeTarget,
  type PendingNativeApproval,
  untilAborted,
} from "./native.ts";

export type ActionReply = Receipt | { readonly state: "invalid_envelope" };

// A plan runs on the native side from checked local profile data. Resolving a
// plan must not request credentials, prompt, or connect to a mutation sink.
export interface NativeActionPlan {
  readonly target: NativeTarget;
  readonly mutationKey?: MutationKey;
  prepare?(
    caller: NativeCaller,
    journal: VaultJournal,
    signal: AbortSignal,
  ): Promise<Refusal | undefined>;
  execute(lease: NativeLease, operation: JournalOperation, journal: VaultJournal): Promise<void>;
  reconcileSave?(lease: NativeLease, journal: VaultJournal): Promise<Refusal | undefined>;
}

export interface NativeActionProfiles {
  resolve(request: ActionRequest): NativeActionPlan | Refusal;
}

// The caller enters from authenticated IPC, never from the action JSON. These
// methods do not install a listener or expose a generic executable or resolver.
export class NativeActionWorker {
  readonly #approvals: NativeApprovals;
  readonly #journal: VaultJournal;
  readonly #profiles: NativeActionProfiles;

  constructor(approvals: NativeApprovals, journal: VaultJournal, profiles: NativeActionProfiles) {
    if (approvals.enrollmentId !== journal.enrollmentId) {
      throw new Error("native journal belongs to another enrollment");
    }
    this.#approvals = approvals;
    this.#journal = journal;
    this.#profiles = profiles;
  }

  async run(input: unknown, caller: NativeCaller): Promise<ActionReply> {
    const request = parseActionRequest(input);
    if (!request) {
      return { state: "invalid_envelope" };
    }
    if (request.provider === "bitwarden") {
      return refusal(request, "manual_only");
    }
    let pending: PendingNativeApproval | Refusal | undefined;
    let lease: NativeLease | undefined;
    let reserved = false;
    try {
      const statusDenied = this.#approvals.statusRefusal(request, caller);
      if (statusDenied) {
        return refusal(request, statusDenied);
      }
      const previous = this.#journal.status(request, caller);
      if (previous) {
        return previous;
      }
      const plan = this.#profiles.resolve(request);
      if (typeof plan === "string") {
        return refusal(request, plan);
      }
      pending = this.#approvals.begin(request, plan.target, caller);
      if (typeof pending === "string") {
        return refusal(request, pending);
      }
      const operation = this.#journal.reserve(request, caller, {
        targetDigest: plan.target.digest,
        ...(plan.mutationKey ? { mutationKey: plan.mutationKey } : {}),
      });
      if ("outcome" in operation) {
        return operation;
      }
      reserved = true;
      const prepare = plan.prepare?.bind(plan);
      const signal = pending.signal;
      const unready =
        prepare && (await untilAborted(signal, () => prepare(caller, this.#journal, signal)));
      const preflightDenied = pending.failure() ?? unready;
      if (preflightDenied) {
        return operation.finish({ state: "refused", code: preflightDenied });
      }
      const approved = await pending.approve();
      if (typeof approved === "string") {
        return operation.finish({ state: "refused", code: approved });
      }
      lease = approved;
      const current = this.#profiles.resolve(request);
      if (
        typeof current === "string" ||
        current.target.digest !== plan.target.digest ||
        current.mutationKey !== plan.mutationKey
      ) {
        return operation.finish({ state: "refused", code: "scope_changed" });
      }
      const failed = lease.failure();
      if (failed) {
        return operation.finish({ state: "refused", code: failed });
      }
      await untilAborted(approved.signal, () => plan.execute(approved, operation, this.#journal));
      // Only the journal can vouch for a mutation receipt; never forward a
      // return value, child stream, exception, or object from a provider port.
      const ended = this.#journal.status(request, caller);
      if (ended && ended.outcome.state !== "running") {
        return ended;
      }
    } catch {
      // The persisted dispatch marker, not an exception or a timeout, decides
      // what can be asserted about the effect.
    } finally {
      if (lease) {
        lease.close();
      } else if (pending && typeof pending !== "string") {
        pending.close();
      }
    }
    if (!reserved) {
      return refusal(request, "storage_unavailable");
    }
    try {
      return this.#journal.interrupted(request, caller) ?? unknownAfterReservation(request);
    } catch {
      // An unreadable journal cannot prove that a mutation did or did not run.
      return unknownAfterReservation(request);
    }
  }

  async reconcileSave(input: unknown, caller: NativeCaller): Promise<ActionReply> {
    const request = parseActionRequest(input);
    if (!request) {
      return { state: "invalid_envelope" };
    }
    if (request.provider === "bitwarden") {
      return refusal(request, "manual_only");
    }
    if (request.action !== "save_new") {
      return refusal(request, "invalid_selection");
    }
    let pending: PendingNativeApproval | undefined;
    try {
      const statusDenied = this.#approvals.statusRefusal(request, caller);
      if (statusDenied) {
        return refusal(request, statusDenied);
      }
      const before = this.#journal.status(request, caller);
      if (before?.outcome.state !== "unknown" || before.outcome.stage !== "save") {
        return refusal(request, "reconciliation_required");
      }
      const plan = this.#profiles.resolve(request);
      if (typeof plan === "string" || !plan.reconcileSave) {
        return refusal(request, "invalid_selection");
      }
      const approval = this.#approvals.begin(request, plan.target, caller, "reconcile_save");
      if (typeof approval === "string") {
        return refusal(request, approval);
      }
      pending = approval;
      const lease = await pending.approve();
      if (typeof lease === "string") {
        return refusal(request, lease);
      }
      const current = this.#profiles.resolve(request);
      if (
        typeof current === "string" ||
        current.target.digest !== plan.target.digest ||
        current.mutationKey !== plan.mutationKey
      ) {
        return refusal(request, "scope_changed");
      }
      const reconcile = plan.reconcileSave.bind(plan);
      const denied = await untilAborted(lease.signal, () => reconcile(lease, this.#journal));
      if (denied) {
        return refusal(request, denied);
      }
      const observed = this.#journal.status(request, caller);
      return observed?.outcome.state === "saved"
        ? observed
        : refusal(request, lease.failure() ?? "reconciliation_required");
    } catch {
      return refusal(request, "reconciliation_required");
    } finally {
      pending?.close();
    }
  }
}

function refusal(request: ActionRequest, code: Refusal): Receipt {
  return receipt(request, { state: "refused", code });
}

function unknownAfterReservation(request: ActionRequest): Receipt {
  switch (request.action) {
    case "inspect_database":
      return refusal(request, "storage_unavailable");
    case "save_new":
      return receipt(request, { state: "unknown", stage: "save" });
    case "rotate_database":
      return receipt(request, { state: "unknown", stage: "rotate" });
    case "share_recipient":
      return receipt(request, { state: "unknown", stage: "create_share" });
  }
}
