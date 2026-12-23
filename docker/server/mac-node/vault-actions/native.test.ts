import { expect, test as it } from "bun:test";
import type { ActionRequest } from "./contract.ts";
import {
  ACTION_VERSION,
  APPROVAL_MAX_MS,
  EXECUTION_MAX_MS,
  operationId,
  selectionId,
} from "./contract.ts";
import type {
  NativeCaller,
  NativeEnrollment,
  NativeTrustBoundary,
  VerifiedNativeScope,
} from "./native.ts";
import { MAX_NATIVE_LEASE_MS, NativeApprovals, nativeTarget } from "./native.ts";

const enrollment: NativeEnrollment = {
  enrollmentId: "test-enrollment",
  nodeId: "test-node",
  nodeKeyFingerprint: "test-key",
  helperKeyFingerprint: "test-helper",
  owner: "test-owner",
  headscaleDeviceId: "test-tailnet-device",
};
const caller: NativeCaller = {
  owner: "test-owner",
  role: "main",
  session: "main",
  ticket: "q351",
  workspace: "test-workspace",
};
const request: ActionRequest = {
  version: ACTION_VERSION,
  operationId: operationId("1".repeat(32))!,
  selectionId: selectionId("2".repeat(32))!,
  action: "save_new",
  provider: "1password",
};
const target = nativeTarget("save_new", "1password", [
  ["vault", "test-vault"],
  ["item", "canary-login"],
]);

function fixture(override: Partial<NativeTrustBoundary> = {}) {
  let now = 100;
  let grants = 0;
  let biometrics = 0;
  let scope: VerifiedNativeScope | undefined = {
    enrollment,
    caller,
    provider: request.provider,
    action: request.action,
    targetDigest: target.digest,
    operationId: request.operationId,
    selectionId: request.selectionId,
    connectionId: "test-uplink",
    runtimeEpoch: "test-epoch",
    policyRevision: "test-policy",
    leaseUntil: now + MAX_NATIVE_LEASE_MS,
    intent: "execute",
  };
  const listeners = new Set<() => void>();
  const boundary: NativeTrustBoundary = {
    currentScope: () => scope,
    currentStatusScope: () => scope,
    takeOwnerGrant: async (challenge) => {
      grants++;
      return challenge;
    },
    confirmBiometricOnly: async () => {
      biometrics++;
      return "confirmed";
    },
    onChange: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    ...override,
  };
  const approvals = new NativeApprovals(enrollment, boundary, () => now);
  return {
    approvals,
    pending() {
      const p = approvals.begin(request, target, caller);
      if (typeof p === "string") {
        throw new Error(p);
      }
      return p;
    },
    counts: () => [grants, biometrics],
    patch(changes: Partial<VerifiedNativeScope>) {
      if (!scope) {
        throw new Error("revoked fixture");
      }
      scope = { ...scope, ...changes };
      for (const listener of listeners) {
        listener();
      }
    },
    expireBy(elapsed: number) {
      now += elapsed;
      if (scope) {
        scope = { ...scope, leaseUntil: now + MAX_NATIVE_LEASE_MS };
      }
    },
    revoke() {
      scope = undefined;
      for (const listener of listeners) {
        listener();
      }
    },
  };
}

it("an exact authenticated grant and biometric are consumed once; a status read does not prompt", async () => {
  const f = fixture();
  expect(f.approvals.statusRefusal(request, caller)).toBeUndefined();
  expect(f.counts()).toEqual([0, 0]);
  const pending = f.pending();
  const other = f.pending();
  expect(other.challenge.digest).not.toBe(pending.challenge.digest);
  other.close();
  try {
    const [lease, replay] = await Promise.all([pending.approve(), pending.approve()]);
    expect(replay).toBe("approval_denied");
    if (typeof lease === "string") {
      throw new Error(lease);
    }
    expect(lease.valid()).toBe(true);
    expect(f.counts()).toEqual([1, 1]);
    f.patch({ connectionId: "new-uplink" });
    expect(lease.signal.aborted).toBe(true);
    expect(f.approvals.statusRefusal(request, caller)).toBeUndefined();
  } finally {
    pending.close();
  }
});

const drift: readonly Partial<VerifiedNativeScope>[] = [
  { caller: { ...caller, owner: "other" } },
  { caller: { ...caller, workspace: "other" } },
  { caller: { ...caller, role: "owner" } },
  { caller: { ...caller, session: "other" } },
  { caller: { ...caller, ticket: "other" } },
  { enrollment: { ...enrollment, helperKeyFingerprint: "other" } },
  { enrollment: { ...enrollment, nodeKeyFingerprint: "other" } },
  { enrollment: { ...enrollment, headscaleDeviceId: "other" } },
  { enrollment: { ...enrollment, enrollmentId: "other" } },
  { operationId: operationId("3".repeat(32))! },
  { selectionId: selectionId("4".repeat(32))! },
  { targetDigest: "other" },
  { provider: "bitwarden" },
  { action: "share_recipient" },
  { policyRevision: "other" },
  { runtimeEpoch: "other" },
  { intent: "reconcile_save" },
];

it("a change to each exact scope field refuses before consuming a grant", async () => {
  for (const changed of drift) {
    const f = fixture();
    const pending = f.pending();
    try {
      f.patch(changed);
      expect(await pending.approve()).toBe(changed.enrollment ? "wrong_node" : "scope_changed");
      expect(f.counts()).toEqual([0, 0]);
    } finally {
      pending.close();
    }
  }
});

it("local monotonic approval and execution deadlines cannot be renewed by a fresh owner lease", async () => {
  const starting = fixture();
  const overdue = starting.pending();
  starting.expireBy(APPROVAL_MAX_MS);
  expect(await overdue.approve()).toBe("approval_expired");
  const running = fixture();
  const pending = running.pending();
  try {
    const lease = await pending.approve();
    if (typeof lease === "string") {
      throw new Error(lease);
    }
    running.expireBy(EXECUTION_MAX_MS);
    expect(lease.failure()).toBe("approval_expired");
    expect(lease.signal.aborted).toBe(true);
  } finally {
    pending.close();
  }
});

it("revocation interrupts an owner grant call even if the native boundary never responds", async () => {
  const f = fixture({ takeOwnerGrant: () => Promise.withResolvers<never>().promise });
  const pending = f.pending();
  try {
    const waiting = pending.approve();
    f.revoke();
    expect(await waiting).toBe("scope_revoked");
    expect(f.counts()).toEqual([0, 0]);
  } finally {
    pending.close();
  }
});

it("unavailable biometrics and substituted owner grant never permit execution", async () => {
  const unavailable = fixture({ confirmBiometricOnly: async () => "unavailable" });
  expect(await unavailable.pending().approve()).toBe("approval_denied");
  const replaced = fixture({
    takeOwnerGrant: async (challenge) => ({ ...challenge, nonce: "replayed-token" }),
  });
  expect(await replaced.pending().approve()).toBe("approval_denied");
  expect(replaced.counts()).toEqual([0, 0]);
  expect(new NativeApprovals(enrollment).begin(request, target, caller)).toBe("not_configured");
});
