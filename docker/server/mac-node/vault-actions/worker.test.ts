import { expect, test as it, spyOn } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";
import { inspect } from "node:util";
import { type ActionRequest, parseActionRequest } from "./contract.ts";
import { saveMutationKey, VaultJournal } from "./journal.ts";
import {
  NativeApprovals,
  type NativeCaller,
  type NativeEnrollment,
  type NativeTrustBoundary,
  nativeTarget,
  type VerifiedNativeStatusScope,
} from "./native.ts";
import { type NativeActionPlan, NativeActionWorker } from "./worker.ts";

const enrolled: NativeEnrollment = {
  enrollmentId: "fixture-enrollment",
  nodeId: "fixture-mac",
  nodeKeyFingerprint: "fixture-node-key",
  helperKeyFingerprint: "fixture-secure-enclave-key",
  headscaleDeviceId: "fixture-tailnet-device",
  owner: "fixture-owner",
};
const caller: NativeCaller = {
  owner: enrolled.owner,
  role: "main",
  workspace: "fixture-workspace",
  session: "fixture-main",
  ticket: "fixture-ticket",
};
const accountId = "a".repeat(26);
const vaultId = "v".repeat(26);
const canary = "synthetic-provider-error-url-never-returned";

function request(seed: string): ActionRequest {
  const parsed = parseActionRequest({
    version: 1,
    operationId: seed.repeat(32),
    selectionId: "1".repeat(32),
    provider: "1password",
    action: "save_new",
  });
  if (!parsed) {
    throw new Error("invalid test operation");
  }
  return parsed;
}

it("wrong device or old envelope cannot dispatch; lost reply never duplicates a native write", async () => {
  const directory = mkdtempSync(join(tmpdir(), "vault-actions-test-"));
  const path = join(directory, "journal.sqlite");
  const initial = request("2");
  const other = request("3");
  const hanging = request("4");
  let device = { ...enrolled, nodeId: "same-name-reenrolled-mac" };
  let actionLive = true;
  const watchers = new Set<() => void>();
  let confirms = 0;
  let writes = 0;
  const target = nativeTarget("save_new", "1password", [
    ["Account", accountId],
    ["Vault", vaultId],
    ["New item", "fixture-title"],
  ]);
  const plan: NativeActionPlan = {
    target,
    mutationKey: saveMutationKey({ accountId, vaultId }, "fixture-title"),
    execute(_lease, operation): Promise<void> {
      const denied = operation.dispatch();
      if (denied) {
        operation.finish({ state: "refused", code: denied });
        return Promise.resolve();
      }
      writes += 1;
      return Promise.reject(new Error(canary));
    },
  };
  const entered = Promise.withResolvers<void>();
  const hangingPlan: NativeActionPlan = {
    target: nativeTarget("save_new", "1password", [
      ["Account", accountId],
      ["Vault", vaultId],
      ["New item", "hanging-fixture-title"],
    ]),
    mutationKey: saveMutationKey({ accountId, vaultId }, "hanging-fixture-title"),
    execute(_lease, operation): Promise<void> {
      const denied = operation.dispatch();
      if (denied) {
        return Promise.reject(new Error("fixture could not reserve its dispatch"));
      }
      entered.resolve();
      return Promise.withResolvers<void>().promise;
    },
  };
  const profiles = {
    resolve: (input: ActionRequest): NativeActionPlan =>
      input.operationId === hanging.operationId ? hangingPlan : plan,
  };
  const used = new Set<string>();
  const statusScope = (input: ActionRequest): VerifiedNativeStatusScope => ({
    enrollment: device,
    caller,
    connectionId: "fixture-uplink",
    policyRevision: "fixture-policy",
    runtimeEpoch: "fixture-run",
    provider: input.provider,
    action: input.action,
    operationId: input.operationId,
    selectionId: input.selectionId,
    leaseUntil: 1000,
  });
  const boundary: NativeTrustBoundary = {
    currentStatusScope: statusScope,
    currentScope(input, intent) {
      return actionLive
        ? { ...statusScope(input), targetDigest: profiles.resolve(input).target.digest, intent }
        : undefined;
    },
    takeOwnerGrant(challenge) {
      if (used.has(challenge.digest)) {
        return Promise.resolve(undefined);
      }
      used.add(challenge.digest);
      return Promise.resolve(challenge);
    },
    confirmBiometricOnly() {
      confirms += 1;
      return Promise.resolve("confirmed");
    },
    onChange(recheck) {
      watchers.add(recheck);
      return () => watchers.delete(recheck);
    },
  };
  const approvals = new NativeApprovals(enrolled, boundary, () => 0);
  let journal = new VaultJournal(path, enrolled.enrollmentId);
  try {
    const foreign = new VaultJournal(join(directory, "foreign.sqlite"), "another-enrollment");
    try {
      expect(() => new NativeActionWorker(approvals, foreign, profiles)).toThrow(
        "another enrollment",
      );
    } finally {
      foreign.close();
    }
    const unpaired = new NativeActionWorker(new NativeApprovals(enrolled), journal, profiles);
    expect(await unpaired.run(initial, caller)).toMatchObject({
      outcome: { state: "refused", code: "not_configured" },
    });
    let worker = new NativeActionWorker(approvals, journal, profiles);
    expect(await worker.run({ ...initial, version: 0 }, caller)).toEqual({
      state: "invalid_envelope",
    });
    expect(await worker.run(initial, caller)).toMatchObject({
      outcome: { state: "refused", code: "wrong_node" },
    });
    expect(writes).toBe(0);
    expect(confirms).toBe(0);
    device = enrolled;
    const stdout = spyOn(process.stdout, "write");
    const stderr = spyOn(process.stderr, "write");
    const diagnostic = spyOn(console, "warn");
    const ran = await worker.run(initial, caller).finally(() => {
      const emissions = inspect([
        ...stdout.mock.calls,
        ...stderr.mock.calls,
        ...diagnostic.mock.calls,
      ]);
      stdout.mockRestore();
      stderr.mockRestore();
      diagnostic.mockRestore();
      expect(emissions).not.toContain(canary);
    });
    expect(ran).toMatchObject({ outcome: { state: "unknown", stage: "save" } });
    expect(JSON.stringify(ran)).not.toContain(canary);
    journal.close();
    journal = new VaultJournal(path, enrolled.enrollmentId);
    worker = new NativeActionWorker(approvals, journal, profiles);
    expect(await worker.run(initial, caller)).toEqual(ran);
    expect(
      await worker.run(initial, { ...caller, session: "unrelated-fixture-session" }),
    ).toMatchObject({
      outcome: { state: "refused", code: "scope_changed" },
    });
    expect(confirms).toBe(1);
    expect(await worker.run(other, caller)).toMatchObject({
      outcome: { code: "reconciliation_required" },
    });
    expect(writes).toBe(1);
    expect(await worker.run({ ...initial, provider: "bitwarden" }, caller)).toMatchObject({
      outcome: { code: "manual_only" },
    });
    expect(writes).toBe(1);
    const inFlight = worker.run(hanging, caller);
    await entered.promise;
    actionLive = false;
    for (const recheck of watchers) {
      recheck();
    }
    const lost = await inFlight;
    expect(lost).toMatchObject({ outcome: { state: "unknown", stage: "save" } });
    expect(await worker.run(hanging, caller)).toEqual(lost);
  } finally {
    journal.close();
    rmSync(directory, { force: true, recursive: true });
  }
});
