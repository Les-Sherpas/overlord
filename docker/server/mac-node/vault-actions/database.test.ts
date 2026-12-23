import { expect, test as it } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { ActionKind, ActionRequest, Receipt } from "./contract.ts";
import { ACTION_VERSION, operationId, selectionId } from "./contract.ts";
import type {
  CredentialFreeDatabaseConnection,
  DatabaseAccountInspection,
  DatabaseClientPort,
  DatabaseGrant,
  DatabasePrincipal,
  DatabaseProfile,
  DatabaseRecovery,
  DatabaseRouteEvidence,
  DatabaseSecretSource,
} from "./database.ts";
import {
  DatabaseWorkflow,
  databaseAccountFingerprint,
  databaseTarget,
  recoveryDatabaseKey,
} from "./database.ts";
import type { JournalOperation } from "./journal.ts";
import { databaseMutationKey, saveMutationKey, VaultJournal } from "./journal.ts";
import { ItemRef, SecretHandle } from "./local.ts";
import type { NativeCaller, NativeEnrollment, NativeTrustBoundary } from "./native.ts";
import { NativeApprovals, nativeTarget } from "./native.ts";

const enrollment: NativeEnrollment = {
  enrollmentId: "fixture-enrollment",
  nodeId: "fixture-node",
  nodeKeyFingerprint: "fixture-node-key",
  helperKeyFingerprint: "fixture-helper-key",
  owner: "fixture-owner",
  headscaleDeviceId: "fixture-device",
};
const caller: NativeCaller = {
  owner: "fixture-owner",
  role: "main",
  session: "main",
  ticket: "fixture-ticket",
  workspace: "fixture-workspace",
};
const vault = { accountId: "a".repeat(26), vaultId: "b".repeat(26) };
const privateVault = { ...vault, vaultId: "c".repeat(26) };
const dba = { user: "fixture-dba", host: "laptop.tailnet.test" };
const target = { user: "fixture-reader", host: "laptop.tailnet.test" };
const other = { user: target.user, host: "alternate.tailnet.test" };
const profile: DatabaseProfile = {
  endpoint: {
    dnsName: "database.synthetic.test",
    port: 3306,
    serverId: "synthetic-server",
    serverVersion: "11.8.4-fixture",
    tlsIdentity: "database.synthetic.test",
    tlsTrustProfile: "fixture-ca",
    headscaleRoute: "fixture-route",
    clientBuild: "fixture-client",
    credentialSafetyProfile: "fixture-no-query-audit-replication",
  },
  dba,
  target,
  privateRecoveryVault: privateVault,
  applicationSchemas: ["synthetic"],
  dbaCredential: {
    snapshot: { ref: ItemRef.onePassword(vault, "d".repeat(26))!, revision: 1 },
    fieldId: "password",
  },
};

function request(n: number, action: ActionKind): ActionRequest {
  return {
    version: ACTION_VERSION,
    operationId: operationId(n.toString(16).padStart(32, "0"))!,
    selectionId: selectionId("e".repeat(32))!,
    action,
    provider: "1password",
  };
}

const recovery: DatabaseRecovery = {
  snapshot: { ref: ItemRef.onePassword(privateVault, "e".repeat(26))!, revision: 1 },
  fieldId: "password",
  saveOperationId: request(2, "save_new").operationId,
  inspectOperationId: request(1, "inspect_database").operationId,
  handoffPlanDigest: "c".repeat(64),
};
const baseline: DatabaseAccountInspection = {
  principal: target,
  authMethods: ["mysql_native_password"],
  effectiveGrants: [
    { privilege: "SELECT", scope: { kind: "schema", schema: "synthetic" }, grantOption: false },
  ],
  roles: [{ name: "synthetic_read", activeByDefault: true, adminOption: false }],
  restrictions: {
    tls: "required",
    cipher: null,
    issuer: null,
    subject: null,
    locked: false,
    maxQueriesPerHour: 0,
    maxUpdatesPerHour: 0,
    maxConnectionsPerHour: 0,
    maxUserConnections: 2,
    maxStatementTimeMs: 2000,
    expiryDays: null,
  },
  passwordChange: "verified_preserving_method_for_current_actor",
};

function accountKey(principal: DatabasePrincipal): string {
  return `${principal.user}@${principal.host}`;
}

function newFixture() {
  const directory = mkdtempSync(join(tmpdir(), "vault-db-fixture-"));
  const path = join(directory, "state.sqlite");
  let journal = new VaultJournal(path, enrollment.enrollmentId);
  const changed: string[] = [];
  const bytesSeen: Uint8Array[] = [];
  const checkpoints: string[] = [];
  const rows = new Map([
    [accountKey(target), { password: "original-a", inspection: baseline }],
    [accountKey(other), { password: "original-b", inspection: { ...baseline, principal: other } }],
  ]);
  const scenario = {
    actor: dba,
    newLoginAs: target,
    stagedAccount: target,
    unsafeRoute: false,
    loseMutationReply: false,
    staleScope: false,
    handoffReady: true,
    revokeDuringChange: false,
    driftDuringSelect: false,
    routeDriftAt: undefined as "staged" | "handoff" | undefined,
    handleFieldId: recovery.fieldId,
  };
  let policyRevision = "current-policy";
  let revisionWatch: (() => void) | undefined;
  let dbaRouteDrifted = false;
  const client: DatabaseClientPort = {
    async connectWithoutCredentials(endpoint): Promise<CredentialFreeDatabaseConnection> {
      checkpoints.push("credential-free route");
      let authenticatedDba = false;
      return {
        get evidence(): DatabaseRouteEvidence {
          return {
            endpoint:
              authenticatedDba && dbaRouteDrifted
                ? { ...endpoint, headscaleRoute: "drifted-route" }
                : endpoint,
            deviceId: scenario.unsafeRoute ? "other-tailnet-device" : enrollment.headscaleDeviceId,
            route: "direct_native_headscale",
            tls: "verified_before_authentication",
            credentials: "protected_from_query_audit_replication_and_diagnostics",
          };
        },
        async authenticateDba(account, secret) {
          bytesSeen.push(secret);
          if (
            accountKey(account) !== accountKey(dba) ||
            new TextDecoder().decode(secret) !== "dba-test-canary"
          ) {
            return;
          }
          authenticatedDba = true;
          return {
            currentUser: async () => scenario.actor,
            inspectAccount: async (account) => rows.get(accountKey(account))?.inspection,
            async changePassword(account, password, approvedFingerprint) {
              const key = accountKey(account);
              const row = rows.get(key);
              if (
                !row ||
                databaseAccountFingerprint(row.inspection, account, profile.applicationSchemas) !==
                  approvedFingerprint
              ) {
                return "unconfirmed";
              }
              changed.push(key);
              bytesSeen.push(password);
              row.password = new TextDecoder().decode(password);
              if (scenario.revokeDuringChange) {
                policyRevision = "lost-uplink";
                revisionWatch?.();
                await Promise.withResolvers<never>().promise;
              }
              if (scenario.loseMutationReply) {
                throw new Error("provider output rotator-test-canary must not leak");
              }
              return "confirmed";
            },
            close() {},
          };
        },
        async authenticateTarget(account, secret) {
          bytesSeen.push(secret);
          if (rows.get(accountKey(account))?.password !== new TextDecoder().decode(secret)) {
            return;
          }
          return {
            currentUser: async () => scenario.newLoginAs,
            selectOne: async () => {
              const row = rows.get(accountKey(account));
              if (row && scenario.driftDuringSelect) {
                row.inspection = {
                  ...row.inspection,
                  restrictions: { ...row.inspection.restrictions, maxUserConnections: 3 },
                };
              }
              return 1;
            },
            close() {},
          };
        },
        close() {},
      };
    },
  };
  const secrets: DatabaseSecretSource = {
    resolveDba: async (_credential, lease) => {
      checkpoints.push("DBA secret");
      return SecretHandle.create(
        new TextEncoder().encode("dba-test-canary"),
        lease,
        "authenticate_dba",
      );
    },
    resolveStaged: async (credential, lease) => {
      if (scenario.routeDriftAt === "staged") {
        dbaRouteDrifted = true;
      }
      const handle = SecretHandle.createRecovery(
        new TextEncoder().encode("rotator-test-canary"),
        lease,
        credential.snapshot,
        scenario.handleFieldId,
      );
      if (scenario.staleScope) {
        policyRevision = "revoked-policy";
        revisionWatch?.();
      }
      if (!handle) {
        return;
      }
      return {
        snapshot: credential.snapshot,
        fieldId: credential.fieldId,
        privacy: "confirmed_private_recovery_vault",
        account: scenario.stagedAccount,
        endpoint: { dnsName: "database.synthetic.test", port: 3306 },
        handle,
      };
    },
    handoffReady: async () => {
      if (scenario.routeDriftAt === "handoff") {
        dbaRouteDrifted = true;
      }
      return scenario.handoffReady ? "confirmed_ready" : undefined;
    },
  };
  const workflow = new DatabaseWorkflow(client, secrets);

  function reserve(input: ActionRequest, targetDigest: string): JournalOperation {
    const mutationKey =
      input.action === "rotate_database"
        ? databaseMutationKey(profile.endpoint.serverId, profile.target.user, profile.target.host)
        : undefined;
    const reserved = journal.reserve(input, caller, {
      targetDigest,
      ...(mutationKey ? { mutationKey } : {}),
    });
    if ("outcome" in reserved) {
      throw new Error(reserved.outcome.state);
    }
    return reserved;
  }

  async function run(
    n: number,
    action: "inspect_database" | "rotate_database",
    available = true,
  ): Promise<Receipt> {
    const input = request(n, action);
    const selection = databaseTarget(
      action,
      profile,
      action === "rotate_database" ? recovery : undefined,
    );
    if (!selection) {
      throw new Error("invalid test selection");
    }
    const boundary: NativeTrustBoundary = {
      currentScope: (req, intent) => ({
        enrollment,
        caller,
        operationId: req.operationId,
        selectionId: req.selectionId,
        action: req.action,
        provider: req.provider,
        connectionId: "fixture-uplink",
        targetDigest: selection.digest,
        policyRevision,
        runtimeEpoch: "fixture-epoch",
        leaseUntil: 1000,
        intent,
      }),
      currentStatusScope: () => undefined,
      takeOwnerGrant: async (challenge) => challenge,
      confirmBiometricOnly: async () => "confirmed",
      onChange: (listener) => {
        revisionWatch = listener;
        return () => {
          revisionWatch = undefined;
        };
      },
    };
    const pending = new NativeApprovals(enrollment, boundary, () => 10).begin(
      input,
      selection,
      caller,
    );
    if (typeof pending === "string") {
      throw new Error(pending);
    }
    try {
      const lease = await pending.approve();
      if (typeof lease === "string") {
        throw new Error(lease);
      }
      const operation = reserve(input, selection.digest);
      const selected = available ? workflow : new DatabaseWorkflow();
      return await selected.run(
        action === "inspect_database"
          ? { kind: action, profile, lease, operation }
          : { kind: action, profile, lease, operation, recovery, journal },
      );
    } finally {
      pending.close();
    }
  }

  return {
    run,
    scenario,
    rows,
    changed,
    bytesSeen,
    checkpoints,
    stage(binding: string | null = recoveryDatabaseKey(profile)) {
      const title = "synthetic recovery";
      const selection = nativeTarget("save_new", "1password", [["private recovery", title]]);
      const result = journal.reserve(request(2, "save_new"), caller, {
        targetDigest: selection.digest,
        mutationKey: saveMutationKey(privateVault, title),
      });
      if ("outcome" in result) {
        throw new Error(result.outcome.state);
      }
      expect(result.dispatch()).toBeUndefined();
      result.confirmSave(recovery.snapshot, binding ?? undefined);
    },
    status: (n: number) => journal.status(request(n, "rotate_database"), caller),
    restart() {
      journal.close();
      journal = new VaultJournal(path, enrollment.enrollmentId);
    },
    close() {
      journal.close();
      rmSync(directory, { recursive: true, force: true });
    },
  };
}

async function prepared() {
  const fixture = newFixture();
  try {
    expect((await fixture.run(1, "inspect_database")).outcome).toEqual({ state: "inspected" });
    fixture.stage();
    return fixture;
  } catch (error) {
    fixture.close();
    throw error;
  }
}

it("updates the exact host-qualified row once and verifies the new login under unchanged restrictions", async () => {
  const f = await prepared();
  try {
    expect((await f.run(3, "rotate_database")).outcome).toEqual({ state: "rotated_and_verified" });
    expect(f.changed).toEqual([accountKey(target)]);
    expect(f.rows.get(accountKey(other))?.password).toBe("original-b");
    expect(f.rows.get(accountKey(target))?.inspection).toEqual(baseline);
    expect(f.bytesSeen.map((bytes) => bytes.every((byte) => byte === 0))).toEqual([
      true,
      true,
      true,
      true,
    ]);
    f.restart();
    expect(f.status(3)?.outcome).toEqual({ state: "rotated_and_verified" });
    expect((await f.run(4, "rotate_database")).outcome).toEqual({
      state: "refused",
      code: "reconciliation_required",
    });
    expect(f.changed).toEqual([accountKey(target)]);
  } finally {
    f.close();
  }
});

it("rejects unsafe routes before resolving any credential, and checks CURRENT_USER rather than the supplied DBA identity", async () => {
  const f = newFixture();
  try {
    f.scenario.unsafeRoute = true;
    expect((await f.run(1, "inspect_database")).outcome).toEqual({
      state: "refused",
      code: "unsafe_database_route",
    });
    expect(f.checkpoints).toEqual(["credential-free route"]);
    f.scenario.unsafeRoute = false;
    f.scenario.actor = { ...dba, host: other.host };
    expect((await f.run(3, "inspect_database")).outcome).toEqual({
      state: "refused",
      code: "incorrect_database_actor",
    });
    expect((await f.run(4, "inspect_database", false)).outcome).toEqual({
      state: "refused",
      code: "database_unavailable",
    });
    expect(f.changed).toEqual([]);
  } finally {
    f.close();
  }
});

it("role/policy drift, unavailable handoff and changed prior restrictions each stop before the mutation", async () => {
  const f = await prepared();
  try {
    f.scenario.staleScope = true;
    expect((await f.run(3, "rotate_database")).outcome).toEqual({
      state: "refused",
      code: "scope_changed",
    });
    f.scenario.staleScope = false;
    f.scenario.handoffReady = false;
    expect((await f.run(4, "rotate_database")).outcome).toEqual({
      state: "refused",
      code: "transport_unavailable",
    });
    f.scenario.handoffReady = true;
    f.scenario.stagedAccount = other;
    expect((await f.run(5, "rotate_database")).outcome).toEqual({
      state: "refused",
      code: "recovery_not_confirmed",
    });
    const row = f.rows.get(accountKey(target))!;
    row.inspection = {
      ...baseline,
      restrictions: { ...baseline.restrictions, maxUserConnections: 3 },
    };
    expect((await f.run(6, "rotate_database")).outcome).toEqual({
      state: "refused",
      code: "database_preflight_failed",
    });
    expect(f.changed).toEqual([]);
  } finally {
    f.close();
  }
});

it("refuses authenticated DBA route drift during staged-secret or handoff preflight", async () => {
  for (const phase of ["staged", "handoff"] as const) {
    const f = await prepared();
    try {
      f.scenario.routeDriftAt = phase;
      expect((await f.run(3, "rotate_database")).outcome).toEqual({
        state: "refused",
        code: "unsafe_database_route",
      });
      expect(f.changed).toEqual([]);
    } finally {
      f.close();
    }
  }
});

it("only accepts effective reads scoped to explicitly approved application schemas", () => {
  const grant = (
    privilege: DatabaseGrant["privilege"],
    scope: DatabaseGrant["scope"],
  ): DatabaseGrant => ({ privilege, scope, grantOption: false });
  const fingerprintWith = (extra: DatabaseGrant, applicationSchemas = profile.applicationSchemas) =>
    databaseAccountFingerprint(
      { ...baseline, effectiveGrants: [...baseline.effectiveGrants, extra] },
      target,
      applicationSchemas,
    );

  expect(fingerprintWith(grant("USAGE", { kind: "global" }))).toBeDefined();
  expect(
    fingerprintWith(grant("SHOW VIEW", { kind: "schema", schema: "synthetic" })),
  ).toBeDefined();
  expect(fingerprintWith(grant("SELECT", { kind: "global" }))).toBeUndefined();
  expect(fingerprintWith(grant("SHOW VIEW", { kind: "global" }))).toBeUndefined();
  expect(fingerprintWith(grant("SELECT", { kind: "schema", schema: "other_app" }))).toBeUndefined();
  expect(
    fingerprintWith(
      grant("SELECT", { kind: "table", schema: "MySQL", table: "user", columns: [] }),
      ["synthetic", "MySQL"],
    ),
  ).toBeUndefined();
  expect(
    databaseTarget("inspect_database", { ...profile, applicationSchemas: [] }),
  ).toBeUndefined();
  expect(
    databaseTarget("inspect_database", { ...profile, applicationSchemas: ["synthetic", "sys"] }),
  ).toBeUndefined();
});

it("refuses an ordinary save or a recovery save scoped to a different DB endpoint", async () => {
  const differentEndpoint = { ...profile, endpoint: { ...profile.endpoint, port: 3307 } };
  for (const binding of [null, recoveryDatabaseKey(differentEndpoint)]) {
    const f = newFixture();
    try {
      expect((await f.run(1, "inspect_database")).outcome).toEqual({ state: "inspected" });
      f.stage(binding);
      f.checkpoints.length = 0;
      expect((await f.run(3, "rotate_database")).outcome).toEqual({
        state: "refused",
        code: "recovery_not_confirmed",
      });
      expect(f.checkpoints).toEqual([]);
      expect(f.changed).toEqual([]);
    } finally {
      f.close();
    }
  }
});

it("rejects a recovery handle minted for a different field even when metadata matches", async () => {
  const f = await prepared();
  try {
    f.scenario.handleFieldId = "different-password-field";
    expect((await f.run(3, "rotate_database")).outcome).toEqual({
      state: "refused",
      code: "recovery_not_confirmed",
    });
    expect(f.changed).toEqual([]);
  } finally {
    f.close();
  }
});

it("does not confirm rotation if account restrictions drift during SELECT 1 on the fresh login", async () => {
  const f = await prepared();
  try {
    f.scenario.driftDuringSelect = true;
    expect((await f.run(3, "rotate_database")).outcome).toEqual({
      state: "rotation_validation_failed",
    });
    expect(f.changed).toEqual([accountKey(target)]);
    f.restart();
    expect(f.status(3)?.outcome).toEqual({ state: "rotation_validation_failed" });
  } finally {
    f.close();
  }
});

it("lost change response remains unknown after restart and blocks another ID; the client diagnostic is not returned", async () => {
  const f = await prepared();
  try {
    f.scenario.loseMutationReply = true;
    expect((await f.run(3, "rotate_database")).outcome).toEqual({
      state: "unknown",
      stage: "rotate",
    });
    f.restart();
    expect(f.status(3)?.outcome).toEqual({ state: "unknown", stage: "rotate" });
    f.scenario.loseMutationReply = false;
    expect((await f.run(4, "rotate_database")).outcome).toEqual({
      state: "refused",
      code: "reconciliation_required",
    });
    expect(f.changed).toEqual([accountKey(target)]);
  } finally {
    f.close();
  }
});

it("revoked while the client is stuck during dispatch yields unknown and wipes borrowed secret bytes", async () => {
  const f = await prepared();
  try {
    f.scenario.revokeDuringChange = true;
    expect((await f.run(3, "rotate_database")).outcome).toEqual({
      state: "unknown",
      stage: "rotate",
    });
    expect(f.changed).toEqual([accountKey(target)]);
    expect(f.bytesSeen.at(-1)?.every((byte) => byte === 0)).toBe(true);
    f.restart();
    expect(f.status(3)?.outcome).toEqual({ state: "unknown", stage: "rotate" });
  } finally {
    f.close();
  }
});

it("a successful login authenticating the other same-name host row cannot release the staged item", async () => {
  const f = await prepared();
  try {
    f.scenario.newLoginAs = other;
    expect((await f.run(3, "rotate_database")).outcome).toEqual({
      state: "rotation_validation_failed",
    });
    expect(f.changed).toEqual([accountKey(target)]);
    f.restart();
    expect(f.status(3)?.outcome).toEqual({ state: "rotation_validation_failed" });
    expect((await f.run(4, "rotate_database")).outcome).toEqual({
      state: "refused",
      code: "reconciliation_required",
    });
  } finally {
    f.close();
  }
});
