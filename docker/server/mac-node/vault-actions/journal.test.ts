import { expect, test as it } from "bun:test";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { ActionKind, ActionRequest, Receipt } from "./contract.ts";
import { ACTION_VERSION, operationId, selectionId } from "./contract.ts";
import type { JournalOperation } from "./journal.ts";
import { databaseMutationKey, saveMutationKey, shareMutationKey, VaultJournal } from "./journal.ts";
import type { ItemSnapshot } from "./local.ts";
import { ItemRef } from "./local.ts";
import type {
  NativeCaller,
  NativeEnrollment,
  NativeTrustBoundary,
  VerifiedNativeScope,
} from "./native.ts";
import { NativeApprovals, nativeTarget } from "./native.ts";

const enrollment: NativeEnrollment = {
  enrollmentId: "journal-enrollment",
  nodeId: "node",
  nodeKeyFingerprint: "node-key",
  helperKeyFingerprint: "helper-key",
  owner: "owner",
  headscaleDeviceId: "device",
};
const caller: NativeCaller = {
  owner: "owner",
  role: "main",
  session: "main",
  ticket: "ticket",
  workspace: "workspace",
};
const vault = { accountId: "a".repeat(26), vaultId: "b".repeat(26) };
const snapshot: ItemSnapshot = { ref: ItemRef.onePassword(vault, "c".repeat(26))!, revision: 1 };
const title = "test-journal-canary-title-93f";
const target = nativeTarget("save_new", "1password", [
  ["private vault", vault.vaultId],
  ["title", title],
]);
const selection = { targetDigest: target.digest, mutationKey: saveMutationKey(vault, title) };

function request(n: number, action: ActionKind = "save_new"): ActionRequest {
  return {
    version: ACTION_VERSION,
    operationId: operationId(n.toString(16).padStart(32, "0"))!,
    selectionId: selectionId("f".repeat(32))!,
    action,
    provider: "1password",
  };
}

function operation(value: JournalOperation | Receipt): JournalOperation {
  if ("outcome" in value) {
    throw new Error(value.outcome.state);
  }
  return value;
}

async function temporaryJournal(
  run: (
    path: string,
    open: (enrollmentId?: string) => VaultJournal,
    close: (journal: VaultJournal) => void,
  ) => void | Promise<void>,
) {
  const dir = mkdtempSync(join(tmpdir(), "vault-journal-"));
  const path = join(dir, "state.sqlite");
  const journals = new Set<VaultJournal>();
  try {
    await run(
      path,
      (enrollmentId = enrollment.enrollmentId) => {
        const journal = new VaultJournal(path, enrollmentId);
        journals.add(journal);
        return journal;
      },
      (journal) => {
        journals.delete(journal);
        journal.close();
      },
    );
  } finally {
    for (const journal of journals) {
      journal.close();
    }
    rmSync(dir, { recursive: true, force: true });
  }
}

it("same ID serializes, exact selection conflicts, lost response keeps provider truth, caller/enrollment cannot read it", async () => {
  await temporaryJournal((path, open, close) => {
    const journal = open();
    const original = request(1);
    const execution = operation(journal.reserve(original, caller, selection));
    // Both attempts reserved a write while the provider still had no matching item.
    const competing = operation(
      open().reserve(request(2), caller, {
        targetDigest: "2".repeat(64),
        mutationKey: saveMutationKey(vault, `  ${title.toUpperCase()} `),
      }),
    );
    expect(journal.reserve(original, caller, selection)).toHaveProperty("outcome", {
      state: "running",
    });
    expect(
      journal.reserve(original, caller, { ...selection, targetDigest: "2".repeat(64) }),
    ).toHaveProperty("outcome", { state: "refused", code: "operation_conflict" });
    expect(execution.dispatch()).toBeUndefined();
    expect(execution.dispatch()).toBe("operation_conflict");
    execution.confirmSave(snapshot);
    expect(competing.dispatch()).toBe("item_exists");
    competing.finish({ state: "refused", code: "item_exists" });
    close(journal);
    const restarted = open();
    expect(restarted.enrollmentId).toBe(enrollment.enrollmentId);
    expect(operation(restarted.reserve(request(3), caller, selection)).dispatch()).toBe(
      "item_exists",
    );
    expect(
      restarted.confirmedRecovery(original.operationId, snapshot, "b".repeat(64), caller),
    ).toBe(false);
    expect(restarted.status(original, caller)?.outcome).toEqual({
      state: "saved",
      evidence: "provider_receipt",
    });
    const outsider: NativeCaller = { ...caller, session: "worker" };
    expect(restarted.status(original, outsider)).toBeUndefined();
    expect(restarted.confirmedSnapshot(original.operationId, "saved", outsider)).toBeUndefined();
    expect(
      restarted.confirmedSnapshot(original.operationId, "saved", caller)?.ref.onePasswordIdentity(),
    ).toEqual(snapshot.ref.onePasswordIdentity());
    expect(open("different-enrollment").status(original, caller)).toBeUndefined();
    expect(readFileSync(path).includes(title)).toBe(false);
  });
});

it("only exact approved reconciliation changes a save-title block from unknown to item_exists", async () => {
  await temporaryJournal(async (_path, open, close) => {
    const journal = open();
    const original = request(1);
    expect(operation(journal.reserve(original, caller, selection)).dispatch()).toBeUndefined();
    close(journal);
    const restarted = open();
    expect(restarted.status(original, caller)?.outcome).toEqual({
      state: "unknown",
      stage: "save",
    });
    const duplicate = operation(
      restarted.reserve(request(2), caller, {
        targetDigest: "f".repeat(64),
        mutationKey: saveMutationKey(vault, `  ${title.toUpperCase()} `),
      }),
    );
    expect(duplicate.dispatch()).toBe("reconciliation_required");
    duplicate.finish({ state: "refused", code: "reconciliation_required" });
    const approval: NativeTrustBoundary = {
      currentScope: (req, intent): VerifiedNativeScope => ({
        enrollment,
        caller,
        provider: req.provider,
        action: req.action,
        targetDigest: target.digest,
        operationId: req.operationId,
        selectionId: req.selectionId,
        connectionId: "uplink",
        policyRevision: "policy",
        runtimeEpoch: "epoch",
        leaseUntil: 1000,
        intent,
      }),
      currentStatusScope: () => undefined,
      takeOwnerGrant: async (challenge) => challenge,
      confirmBiometricOnly: async () => "confirmed",
      onChange: () => () => {},
    };
    const approvals = new NativeApprovals(enrollment, approval, () => 10);
    const recoveryBinding = "b".repeat(64);
    const evidence = {
      snapshot,
      title,
      operationTag: `overlord-vault-op-${original.operationId}`,
      recoveryBinding,
    };
    for (const intent of ["execute", "reconcile_save"] as const) {
      const pending = approvals.begin(original, target, caller, intent);
      if (typeof pending === "string") {
        throw new Error(pending);
      }
      try {
        const lease = await pending.approve();
        if (typeof lease === "string") {
          throw new Error(lease);
        }
        if (intent === "execute") {
          expect(restarted.reconcileSave(lease, evidence).outcome).toEqual({
            state: "refused",
            code: "unauthorized",
          });
        } else {
          expect(
            restarted.reconcileSave(lease, { ...evidence, title: "different-title" }).outcome,
          ).toEqual({ state: "refused", code: "reconciliation_required" });
          expect(restarted.reconcileSave(lease, evidence).outcome).toEqual({
            state: "saved",
            evidence: "reconciled",
          });
        }
      } finally {
        pending.close();
      }
    }
    expect(restarted.status(original, caller)?.outcome).toEqual({
      state: "saved",
      evidence: "reconciled",
    });
    expect(restarted.reserve(original, caller, selection)).toHaveProperty("outcome", {
      state: "saved",
      evidence: "reconciled",
    });
    const checked = open();
    expect(operation(checked.reserve(request(3), caller, selection)).dispatch()).toBe(
      "item_exists",
    );
    expect(checked.confirmedRecovery(original.operationId, snapshot, recoveryBinding, caller)).toBe(
      true,
    );
    expect(checked.confirmedRecovery(original.operationId, snapshot, "d".repeat(64), caller)).toBe(
      false,
    );
  });
});

it("an adapter-confirmed pre-call refusal keeps its receipt without poisoning the share target", async () => {
  await temporaryJournal((_path, open) => {
    const first = request(22, "share_recipient");
    const chosen = {
      targetDigest: "a".repeat(64),
      mutationKey: shareMutationKey(snapshot, "refused-share@example.test"),
    };
    const journal = open();
    const execution = operation(journal.reserve(first, caller, chosen));
    expect(execution.dispatch()).toBeUndefined();
    expect(execution.refuseUnattempted("stale_snapshot").outcome).toEqual({
      state: "refused",
      code: "stale_snapshot",
    });
    const reopened = open();
    expect(reopened.status(first, caller)?.outcome).toEqual({
      state: "refused",
      code: "stale_snapshot",
    });
    const next = operation(reopened.reserve(request(23, "share_recipient"), caller, chosen));
    expect(next.dispatch()).toBeUndefined();
  });
});

it("share creation survives an interruption and transport uncertainty keeps a separate logical lock", async () => {
  await temporaryJournal((path, open) => {
    const journal = open();
    const recipient = "journal-private@example.test";
    const chosen = {
      targetDigest: "a".repeat(64),
      mutationKey: shareMutationKey(snapshot, recipient),
    };
    const first = request(4, "share_recipient");
    const execution = operation(journal.reserve(first, caller, chosen));
    expect(execution.dispatch()).toBeUndefined();
    execution.confirmShare();
    expect(open().status(first, caller)?.outcome).toMatchObject({
      state: "share_created",
      transport: "not_attempted",
    });
    execution.beginShareDelivery();
    expect(journal.interrupted(first, caller)?.outcome).toMatchObject({
      state: "share_created",
      transport: "unknown",
    });
    const next = operation(
      open().reserve(request(5, "share_recipient"), caller, {
        targetDigest: "a".repeat(64),
        mutationKey: shareMutationKey({ ...snapshot, revision: 2 }, recipient),
      }),
    );
    expect(next.dispatch()).toBe("reconciliation_required");
    expect(readFileSync(path).includes(recipient)).toBe(false);
  });
});

it("keeps a private recovery vault pinned across restart for its exact account and enrollment", async () => {
  await temporaryJournal((_path, open, close) => {
    const journal = open();
    expect(journal.isPrivateRecoveryVault(vault)).toBe(false);
    journal.pinPrivateRecoveryVault(vault);
    journal.pinPrivateRecoveryVault(vault);
    close(journal);

    const reopened = open();
    expect(reopened.isPrivateRecoveryVault(vault)).toBe(true);
    expect(reopened.isPrivateRecoveryVault({ ...vault, accountId: "d".repeat(26) })).toBe(false);
    expect(reopened.isPrivateRecoveryVault({ ...vault, vaultId: "d".repeat(26) })).toBe(false);
    expect(open("other-enrollment").isPrivateRecoveryVault(vault)).toBe(false);
  });
});

it("only the latest dispatched rotation can prove handoff, even when its outcome is unknown", async () => {
  await temporaryJournal((_path, open) => {
    const journal = open();
    const chosen = {
      targetDigest: "a".repeat(64),
      mutationKey: databaseMutationKey("db-id", "reader", "host"),
    };
    const original = operation(journal.reserve(request(6, "rotate_database"), caller, chosen));
    const handoff = "c".repeat(64);
    expect(original.dispatch(snapshot)).toBeUndefined();
    original.confirmRotation(snapshot, handoff);
    const restarted = open();
    const id = original.request.operationId;
    expect(restarted.confirmedRotation(id, snapshot, handoff, caller)).toBe(true);
    expect(restarted.confirmedRotation(id, snapshot, "b".repeat(64), caller)).toBe(false);
    expect(restarted.confirmedRotation(id, { ...snapshot, revision: 2 }, handoff, caller)).toBe(
      false,
    );
    expect(restarted.confirmedRotation(id, snapshot, handoff, { ...caller, ticket: "other" })).toBe(
      false,
    );
    const repeat = operation(restarted.reserve(request(7, "rotate_database"), caller, chosen));
    expect(repeat.dispatch(snapshot)).toBe("reconciliation_required");
    expect(restarted.confirmedRotation(id, snapshot, handoff, caller)).toBe(true);
    const next = operation(
      restarted.reserve(request(8, "rotate_database"), caller, {
        ...chosen,
        targetDigest: "b".repeat(64),
      }),
    );
    expect(restarted.confirmedRotation(id, snapshot, handoff, caller)).toBe(true);
    const replacement = { ref: ItemRef.onePassword(vault, "d".repeat(26))!, revision: 1 };
    expect(next.dispatch(replacement)).toBeUndefined();
    expect(journal.confirmedRotation(id, snapshot, handoff, caller)).toBe(false);
    expect(journal.confirmedRotation(next.request.operationId, replacement, handoff, caller)).toBe(
      false,
    );
    next.finish({ state: "unknown" });
    const reopened = open();
    expect(reopened.confirmedRotation(id, snapshot, handoff, caller)).toBe(false);
    expect(reopened.status(original.request, caller)?.outcome).toEqual({
      state: "rotated_and_verified",
    });
  });
});
