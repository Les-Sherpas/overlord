import { randomBytes } from "node:crypto";
import type { ActionRequest, OperationId, Refusal } from "./contract.ts";
import {
  type DatabaseProfile,
  type DatabaseRecovery,
  type DatabaseWorkflow,
  databaseTarget,
  recoveryDatabaseKey,
} from "./database.ts";
import {
  databaseMutationKey,
  saveMutationKey,
  shareMutationKey,
  type VaultJournal,
} from "./journal.ts";
import { type ItemSnapshot, SecretHandle } from "./local.ts";
import { type NativeCaller, type NativeLease, nativeTarget } from "./native.ts";
import type {
  OnePasswordAdapter,
  OnePasswordSaveDraft,
  OnePasswordShareApproval,
  OnePasswordShareSelection,
} from "./onepassword.ts";
import type { NativeActionPlan } from "./worker.ts";

type ReadLocalInput = (lease: NativeLease) => Promise<Uint8Array | undefined>;

export type NativeSaveInput =
  | { readonly kind: "owner_input"; readonly read: ReadLocalInput }
  | {
      readonly kind: "private_recovery";
      readonly profile: DatabaseProfile;
      readonly inspectOperationId: OperationId;
      readonly checkPrivateVault: (lease: NativeLease) => Promise<boolean>;
    };

function sameSnapshot(a: ItemSnapshot | undefined, b: ItemSnapshot): boolean {
  const left = a?.ref.onePasswordIdentity();
  const right = b.ref.onePasswordIdentity();
  return (
    !!left &&
    !!right &&
    a?.revision === b.revision &&
    left.itemId === right.itemId &&
    left.vault.accountId === right.vault.accountId &&
    left.vault.vaultId === right.vault.vaultId
  );
}

function recoveryPassword(): Uint8Array {
  // 192 random bits, plus the required upper/lower/digit/symbol classes. The
  // adapter never turns the string into an argument, a ref, or a receipt.
  const random = randomBytes(24);
  try {
    return new TextEncoder().encode(`A9a!${random.toString("base64url")}`);
  } finally {
    random.fill(0);
  }
}

export function saveNewPlan(
  adapter: OnePasswordAdapter,
  draft: OnePasswordSaveDraft,
  source: NativeSaveInput,
): NativeActionPlan | Refusal {
  const exact = Object.freeze({ title: draft.title, username: draft.username });
  const { vault } = adapter;
  const recovery = source.kind === "private_recovery" ? source.profile : undefined;
  if (
    recovery &&
    (vault.accountId !== recovery.privateRecoveryVault.accountId ||
      vault.vaultId !== recovery.privateRecoveryVault.vaultId ||
      exact.username !== recovery.target.user)
  ) {
    return "invalid_selection";
  }
  const recoveryBinding = recovery ? recoveryDatabaseKey(recovery) : undefined;
  const recoveryOption = recovery ? { privateRecovery: true as const } : {};
  const inspectionTarget = recovery ? databaseTarget("inspect_database", recovery) : undefined;
  if (recovery && !inspectionTarget) {
    return "invalid_selection";
  }
  const inspected = (caller: NativeCaller, journal: VaultJournal): boolean =>
    source.kind === "owner_input" ||
    !!(
      inspectionTarget &&
      journal.confirmedInspection(source.inspectOperationId, inspectionTarget.digest, caller)
    );
  const target = nativeTarget("save_new", "1password", [
    ["Provider account", vault.accountId],
    ["Vault", vault.vaultId],
    ["New item", exact.title],
    ["Username (text)", exact.username],
    ["Password (concealed)", source.kind],
    ...(source.kind === "private_recovery" && recovery && recoveryBinding
      ? ([
          ["Prior inspection", source.inspectOperationId],
          ["Recovery DB endpoint", `${recovery.endpoint.dnsName}:${recovery.endpoint.port}`],
          ["Recovery account host", recovery.target.host],
          ["Recovery profile binding", recoveryBinding],
        ] as const)
      : []),
  ]);
  const mutationKey = saveMutationKey(vault, exact.title);
  return {
    target,
    mutationKey,
    prepare(caller, journal): Promise<Refusal | undefined> {
      if (!recovery && journal.isPrivateRecoveryVault(vault)) {
        return Promise.resolve("recovery_not_confirmed");
      }
      return Promise.resolve(inspected(caller, journal) ? undefined : "database_preflight_failed");
    },
    async execute(lease, operation, journal): Promise<void> {
      if (
        lease.intent !== "execute" ||
        lease.targetDigest !== target.digest ||
        operation.targetDigest !== target.digest ||
        operation.mutationKey !== mutationKey
      ) {
        operation.finish({ state: "refused", code: "scope_changed" });
        return;
      }
      if (!inspected(lease.caller, journal)) {
        operation.finish({ state: "refused", code: "database_preflight_failed" });
        return;
      }
      if (source.kind === "private_recovery" && !(await source.checkPrivateVault(lease))) {
        operation.finish({ state: "refused", code: "recovery_not_confirmed" });
        return;
      }
      if (!lease.valid()) {
        operation.finish({ state: "refused", code: lease.failure() ?? "scope_revoked" });
        return;
      }
      if (source.kind === "private_recovery") {
        journal.pinPrivateRecoveryVault(vault);
      } else if (journal.isPrivateRecoveryVault(vault)) {
        operation.finish({ state: "refused", code: "recovery_not_confirmed" });
        return;
      }
      const saveLive = (): boolean =>
        lease.valid() &&
        (recovery
          ? recoveryDatabaseKey(recovery) === recoveryBinding
          : !journal.isPrivateRecoveryVault(vault));
      const authorization = { ...lease, valid: saveLive };
      const bytes =
        source.kind === "private_recovery" ? recoveryPassword() : await source.read(lease);
      const secret = bytes && SecretHandle.create(bytes, authorization, "save");
      if (!secret) {
        operation.finish({
          state: "refused",
          code: lease.failure() ?? (saveLive() ? "invalid_selection" : "scope_changed"),
        });
        return;
      }
      let dispatched = false;
      let blocked: Refusal | undefined;
      const result = await adapter.saveNew({
        authorization,
        draft: exact,
        secret,
        ...recoveryOption,
        checkpoint(stage): Promise<boolean> {
          if (stage !== "save" || !saveLive()) {
            return Promise.resolve(false);
          }
          blocked = operation.dispatch();
          dispatched = !blocked;
          return Promise.resolve(dispatched);
        },
      });
      if ("snapshot" in result) {
        operation.confirmSave(result.snapshot, recoveryBinding);
      } else if (dispatched) {
        if (result.outcome.state === "refused") {
          operation.refuseUnattempted(result.outcome.code);
        } else {
          operation.finish({ state: "unknown" });
        }
      } else {
        operation.finish({
          state: "refused",
          code:
            blocked ??
            (result.outcome.state === "refused" ? result.outcome.code : "provider_unavailable"),
        });
      }
    },
    async reconcileSave(lease, journal) {
      if (lease.intent !== "reconcile_save" || lease.targetDigest !== target.digest) {
        return "scope_changed";
      }
      if (!recovery && journal.isPrivateRecoveryVault(vault)) {
        return "recovery_not_confirmed";
      }
      const operationId = lease.request.operationId;
      const found = await adapter.reconcileSave({
        authorization: lease,
        operationId,
        draft: exact,
        ...recoveryOption,
      });
      if (!("snapshot" in found)) {
        return found.outcome.state === "refused" ? found.outcome.code : "reconciliation_required";
      }
      const reconciled = journal.reconcileSave(lease, {
        snapshot: found.snapshot,
        title: exact.title,
        operationTag: `overlord-vault-op-${operationId}`,
        ...(recoveryBinding ? { recoveryBinding } : {}),
      });
      return reconciled.outcome.state === "refused" ? reconciled.outcome.code : undefined;
    },
  };
}

export function inspectDatabasePlan(
  workflow: DatabaseWorkflow,
  profile: DatabaseProfile,
): NativeActionPlan | Refusal {
  const target = databaseTarget("inspect_database", profile);
  if (!target) {
    return "invalid_selection";
  }
  return {
    target,
    async execute(lease, operation): Promise<void> {
      await workflow.run({ kind: "inspect_database", profile, lease, operation });
    },
  };
}

export function rotateDatabasePlan(
  workflow: DatabaseWorkflow,
  profile: DatabaseProfile,
  recovery: DatabaseRecovery,
): NativeActionPlan | Refusal {
  const target = databaseTarget("rotate_database", profile, recovery);
  if (!target) {
    return "invalid_selection";
  }
  return {
    target,
    mutationKey: databaseMutationKey(
      profile.endpoint.serverId,
      profile.target.user,
      profile.target.host,
    ),
    async execute(lease, operation, journal): Promise<void> {
      await workflow.run({ kind: "rotate_database", profile, recovery, journal, lease, operation });
    },
  };
}

export interface NativeShareSelection extends Omit<OnePasswordShareSelection, "privateRecovery"> {
  readonly routeId: string;
  readonly origin:
    | { readonly kind: "existing" }
    | { readonly kind: "private_recovery"; readonly rotationOperation: OperationId };
}

export async function checkRecoveryHandoff(
  adapter: OnePasswordAdapter,
  request: ActionRequest,
  selection: NativeShareSelection,
  recovery: DatabaseRecovery,
  lease: NativeLease,
): Promise<"confirmed_ready" | undefined> {
  if (
    lease.intent !== "execute" ||
    lease.request.action !== "rotate_database" ||
    !lease.valid() ||
    selection.origin.kind !== "private_recovery" ||
    selection.origin.rotationOperation !== lease.request.operationId ||
    !sameSnapshot(recovery.snapshot, selection.snapshot)
  ) {
    return;
  }
  const share = shareRecipientPlan(request, adapter, selection);
  if (typeof share === "string" || share.target.digest !== recovery.handoffPlanDigest) {
    return;
  }
  // This is a metadata-only provider/recipient/transport check, not an
  // authorization to execute the future share or a replacement for Touch ID.
  const allowed = await adapter.prepareShare(
    request,
    { ...selection, privateRecovery: true },
    lease.signal,
  );
  return allowed.ok && allowed.value.routeId === selection.routeId && lease.valid()
    ? "confirmed_ready"
    : undefined;
}

export function shareRecipientPlan(
  request: ActionRequest,
  adapter: OnePasswordAdapter,
  selection: NativeShareSelection,
): NativeActionPlan | Refusal {
  const { routeId, mailbox, ttlSeconds, viewLimit, origin } = selection;
  const snapshot = Object.freeze({
    ref: selection.snapshot.ref,
    revision: selection.snapshot.revision,
  });
  const item = snapshot.ref.onePasswordIdentity();
  if (
    !item ||
    item.vault.accountId !== adapter.vault.accountId ||
    item.vault.vaultId !== adapter.vault.vaultId
  ) {
    return "invalid_selection";
  }
  const target = nativeTarget("share_recipient", "1password", [
    ["Provider account", item.vault.accountId],
    ["Vault", item.vault.vaultId],
    ["Item", item.itemId],
    ["Item revision", snapshot.revision],
    ["Authenticated recipient", mailbox],
    ["Maximum views", viewLimit],
    ["Lifetime in seconds", ttlSeconds],
    ["Native private transport", routeId],
    ...(origin.kind === "private_recovery"
      ? ([["Verified rotation operation", origin.rotationOperation]] as const)
      : []),
  ]);
  const mutationKey = shareMutationKey(snapshot, mailbox);
  let approval: OnePasswordShareApproval | undefined;
  const verifiedRotation = (caller: NativeCaller, journal: VaultJournal): boolean =>
    origin.kind === "existing"
      ? !journal.isPrivateRecoveryVault(item.vault)
      : journal.isPrivateRecoveryVault(item.vault) &&
        journal.confirmedRotation(origin.rotationOperation, snapshot, target.digest, caller);
  return {
    target,
    mutationKey,
    async prepare(caller, journal, signal): Promise<Refusal | undefined> {
      if (!verifiedRotation(caller, journal)) {
        return "recovery_not_confirmed";
      }
      const ready = await adapter.prepareShare(
        request,
        {
          snapshot,
          mailbox,
          ttlSeconds,
          viewLimit,
          ...(origin.kind === "private_recovery" ? { privateRecovery: true } : {}),
        },
        signal,
      );
      if (!ready.ok) {
        return ready.code;
      }
      if (ready.value.routeId !== routeId) {
        return "transport_unavailable";
      }
      approval = ready.value;
      return undefined;
    },
    async execute(lease, operation, journal): Promise<void> {
      if (
        !approval ||
        lease.intent !== "execute" ||
        lease.targetDigest !== target.digest ||
        operation.targetDigest !== target.digest ||
        operation.mutationKey !== mutationKey
      ) {
        operation.finish({ state: "refused", code: "scope_changed" });
        return;
      }
      if (!verifiedRotation(lease.caller, journal)) {
        operation.finish({ state: "refused", code: "recovery_not_confirmed" });
        return;
      }
      let dispatched = false;
      let created = false;
      let attempted = false;
      let blocked: Refusal | undefined;
      // The SDK adapter checks again after awaits, including the final item
      // read. A newer durable DB dispatch invalidates the old password proof.
      const handoffLive = (): boolean => lease.valid() && verifiedRotation(lease.caller, journal);
      const result = await adapter.shareRecipient({
        authorization: { ...lease, valid: handoffLive },
        approval,
        checkpoint(stage): Promise<boolean> {
          switch (stage) {
            case "create_share": {
              if (!handoffLive()) {
                return Promise.resolve(false);
              }
              blocked = operation.dispatch();
              dispatched = !blocked;
              return Promise.resolve(dispatched);
            }
            case "share_created": {
              operation.confirmShare();
              created = true;
              return Promise.resolve(true);
            }
            case "deliver": {
              if (!(created && handoffLive())) {
                return Promise.resolve(false);
              }
              operation.beginShareDelivery();
              attempted = true;
              return Promise.resolve(true);
            }
            default:
              return Promise.resolve(false);
          }
        },
      });
      if (created) {
        const evidence = result.state === "share_created" ? result.transport : "unknown";
        operation.finishShare(
          attempted ? (evidence === "not_attempted" ? "unknown" : evidence) : "not_attempted",
        );
      } else if (dispatched) {
        if (result.state === "refused") {
          operation.refuseUnattempted(result.code);
        } else {
          operation.finish({ state: "unknown" });
        }
      } else {
        operation.finish({
          state: "refused",
          code: blocked ?? (result.state === "refused" ? result.code : "provider_unavailable"),
        });
      }
    },
  };
}
