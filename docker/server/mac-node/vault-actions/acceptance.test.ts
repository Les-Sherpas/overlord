import { expect, test as it } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";
import {
  AllowedRecipientType,
  AllowedType,
  type Item,
  ItemCategory,
  type ItemOverview,
  ItemShareDuration,
  type ItemShareParams,
  ItemState,
} from "@1password/sdk";
import {
  type ActionKind,
  type ActionRequest,
  parseActionRequest,
  SHARE_TTL_SECONDS,
} from "./contract.ts";
import {
  type DatabaseAccountInspection,
  type DatabaseClientPort,
  type DatabaseProfile,
  type DatabaseRecovery,
  DatabaseWorkflow,
  databaseTarget,
} from "./database.ts";
import { databaseMutationKey, VaultJournal } from "./journal.ts";
import { ItemRef, SecretHandle } from "./local.ts";
import {
  NativeApprovals,
  type NativeCaller,
  type NativeEnrollment,
  type NativeTrustBoundary,
  type VerifiedNativeStatusScope,
} from "./native.ts";
import { OnePasswordAdapter, type OnePasswordSdk } from "./onepassword.ts";
import {
  checkRecoveryHandoff,
  inspectDatabasePlan,
  type NativeShareSelection,
  rotateDatabasePlan,
  saveNewPlan,
  shareRecipientPlan,
} from "./plans.ts";
import { type ActionReply, type NativeActionPlan, NativeActionWorker } from "./worker.ts";

const enrollment: NativeEnrollment = {
  enrollmentId: "paired-fixture",
  nodeId: "synthetic-mac",
  nodeKeyFingerprint: "synthetic-enrollment-key",
  helperKeyFingerprint: "synthetic-os-key",
  headscaleDeviceId: "synthetic-tailnet-device",
  owner: "synthetic-owner",
};
const caller: NativeCaller = {
  owner: enrollment.owner,
  role: "main",
  workspace: "synthetic-workspace",
  session: "synthetic-main",
  ticket: "synthetic-action",
};
const text = new TextDecoder();
const encoder = new TextEncoder();
const vault = { accountId: "a".repeat(26), vaultId: "v".repeat(26) };
const itemId = "i".repeat(26);
const dbaPassword = "synthetic-dba-sink-only";
const inbox = "recipient@example.invalid";
const wrongInbox = "alternate@example.invalid";
const routeId = "fixture-private-route";
const url = `https://share.1password.com/s#${"X".repeat(43)}`;
const draft = { title: "Synthetic private recovery", username: "fixture-reader" };

function request(action: ActionKind, id: string): ActionRequest {
  const parsed = parseActionRequest({
    version: 1,
    provider: "1password",
    action,
    operationId: id.repeat(32),
    selectionId: "f".repeat(32),
  });
  if (!parsed) {
    throw new Error("fixture envelope malformed");
  }
  return parsed;
}

const endpoint = {
  dnsName: "database.example.invalid",
  port: 3306,
  serverId: "isolated-fixture",
  serverVersion: "11.8.3",
  tlsIdentity: "database.example.invalid",
  tlsTrustProfile: "fixture-ca",
  headscaleRoute: "fixture-direct-route",
  clientBuild: "fixture-client",
  credentialSafetyProfile: "fixture-no-query-audit-or-replication-values",
};
const dba = { user: "fixture-admin", host: "laptop.example.invalid" };
const target = { user: draft.username, host: "laptop.example.invalid" };
const otherHost = "analytics.example.invalid";
const account: DatabaseAccountInspection = {
  principal: target,
  authMethods: ["mysql_native_password"],
  effectiveGrants: [
    { privilege: "SELECT", scope: { kind: "schema", schema: "fixture" }, grantOption: false },
  ],
  roles: [],
  restrictions: {
    tls: "required",
    cipher: null,
    issuer: null,
    subject: null,
    locked: false,
    maxQueriesPerHour: 0,
    maxUpdatesPerHour: 0,
    maxConnectionsPerHour: 20,
    maxUserConnections: 2,
    maxStatementTimeMs: 2000,
    expiryDays: null,
  },
  passwordChange: "verified_preserving_method_for_current_actor",
};

it("inspect → private save → one verified host-row rotation → separately approved exact inbox share", async () => {
  const directory = mkdtempSync(join(tmpdir(), "vault-actions-acceptance-"));
  const journal = new VaultJournal(join(directory, "journal.sqlite"), enrollment.enrollmentId);
  try {
    const inspect = request("inspect_database", "1");
    const save = request("save_new", "2");
    const rotate = request("rotate_database", "3");
    const premature = request("share_recipient", "4");
    const share = request("share_recipient", "5");
    const wrongHandoff = request("share_recipient", "6");
    const relabeledRecovery = request("share_recipient", "7");
    const uninspected = request("save_new", "8");
    const plans = new Map<string, NativeActionPlan>();
    const frames: unknown[] = [];
    const confirmations: string[] = [];
    const grantsTaken = new Set<string>();
    const events: string[] = [];
    const scope = (req: ActionRequest): VerifiedNativeStatusScope => ({
      enrollment,
      caller,
      provider: req.provider,
      action: req.action,
      operationId: req.operationId,
      selectionId: req.selectionId,
      connectionId: "fixture-uplink",
      policyRevision: "fixture-policy",
      runtimeEpoch: "fixture-run",
      leaseUntil: 1000,
    });
    const boundary: NativeTrustBoundary = {
      currentStatusScope: scope,
      currentScope(req, intent) {
        const plan = plans.get(req.operationId);
        return plan ? { ...scope(req), targetDigest: plan.target.digest, intent } : undefined;
      },
      takeOwnerGrant(challenge) {
        if (grantsTaken.has(challenge.digest)) {
          return Promise.resolve(undefined);
        }
        grantsTaken.add(challenge.digest);
        return Promise.resolve(challenge);
      },
      confirmBiometricOnly(_challenge, { action }, _signal, intent) {
        confirmations.push(`${action}:${intent}`);
        return Promise.resolve("confirmed");
      },
      onChange: () => () => undefined,
    };
    const worker = new NativeActionWorker(
      new NativeApprovals(enrollment, boundary, () => 0),
      journal,
      {
        resolve: (req) => plans.get(req.operationId) ?? "invalid_selection",
      },
    );
    async function run(req: ActionRequest, plan: NativeActionPlan | string): Promise<ActionReply> {
      if (typeof plan === "string") {
        throw new Error(plan);
      }
      plans.set(req.operationId, plan);
      const answer = await worker.run(JSON.parse(JSON.stringify(req)), caller);
      frames.push(req, answer);
      return answer;
    }

    let savedItem: Item | undefined;
    let issuedShare: ItemShareParams | undefined;
    let beforeProviderRead: (() => void) | undefined;
    let shareCalls = 0;
    let viewed = false;
    const app: OnePasswordSdk = {
      items: {
        list(id): Promise<ItemOverview[]> {
          expect(id).toBe(vault.vaultId);
          if (!savedItem) {
            return Promise.resolve([]);
          }
          const {
            id: item,
            vaultId,
            title,
            category,
            tags,
            websites,
            createdAt,
            updatedAt,
          } = savedItem;
          return Promise.resolve([
            {
              id: item,
              vaultId,
              title,
              category,
              tags,
              websites,
              createdAt,
              updatedAt,
              state: ItemState.Active,
            },
          ]);
        },
        get(id, item): Promise<Item> {
          if (id !== vault.vaultId || item !== itemId || !savedItem) {
            return Promise.reject(new Error("missing synthetic item"));
          }
          beforeProviderRead?.();
          return Promise.resolve(savedItem);
        },
        create(input): Promise<Item> {
          expect(savedItem).toBeUndefined();
          expect(input.vaultId).toBe(vault.vaultId);
          events.push("save_private");
          savedItem = {
            id: itemId,
            vaultId: input.vaultId,
            title: input.title,
            category: ItemCategory.Login,
            version: 1,
            fields: input.fields ?? [],
            tags: input.tags ?? [],
            notes: "",
            sections: [],
            websites: [],
            files: [],
            createdAt: new Date(0),
            updatedAt: new Date(0),
          };
          return Promise.reject(new Error(`synthetic lost save reply: ${dbaPassword} ${url}`));
        },
        shares: {
          getAccountPolicy: () =>
            Promise.resolve({
              allowedTypes: [AllowedType.Authenticated],
              allowedRecipientTypes: [AllowedRecipientType.Email],
              defaultExpiry: ItemShareDuration.OneHour,
              maxExpiry: ItemShareDuration.OneHour,
              maxViews: 1,
              files: { allowed: false, maxSize: 0 },
            }),
          validateRecipients: (_policy, [mailbox]) =>
            Promise.resolve(
              mailbox === inbox ? [{ type: "Email", parameters: { email: mailbox } }] : [],
            ),
          create(item, _policy, params) {
            shareCalls += 1;
            expect(savedItem).toBe(item);
            expect(issuedShare).toBeUndefined();
            events.push("link_created");
            issuedShare = params;
            return Promise.resolve(url);
          },
        },
      },
    };
    const adapter = new OnePasswordAdapter(
      app,
      { vault, purpose: "private_recovery", checkBlacklist: () => Promise.resolve("clear") },
      {
        checkEligibility: () => Promise.resolve({ revision: "fixture-effective-policy" }),
        privateRoute(mailbox) {
          if (mailbox !== inbox) {
            return Promise.resolve(undefined);
          }
          return Promise.resolve({
            id: routeId,
            mailbox,
            verifiedPrivateMailbox: true,
            valid: () => true,
            send(link) {
              expect(link).toBe(url);
              events.push("private_transport_accepted");
              return Promise.resolve({ kind: "accepted", mailbox });
            },
          });
        },
      },
    );
    const passwords = new Map([
      [target.host, "synthetic-old-exact-row"],
      [otherHost, "synthetic-other-row"],
    ]);
    const db: DatabaseClientPort = {
      connectWithoutCredentials(approvedEndpoint) {
        expect(approvedEndpoint).toEqual(endpoint);
        return Promise.resolve({
          evidence: {
            endpoint,
            deviceId: enrollment.headscaleDeviceId,
            route: "direct_native_headscale",
            tls: "verified_before_authentication",
            credentials: "protected_from_query_audit_replication_and_diagnostics",
          },
          authenticateDba(principal, bytes) {
            expect(principal).toEqual(dba);
            expect(text.decode(bytes)).toBe(dbaPassword);
            return Promise.resolve({
              currentUser: () => Promise.resolve(dba),
              inspectAccount(wanted) {
                expect(wanted).toEqual(target);
                return Promise.resolve(account);
              },
              changePassword(wanted, bytes) {
                expect(wanted).toEqual(target);
                expect(events.at(-1)).toBe("save_private");
                events.push("rotate_exact_row");
                passwords.set(wanted.host, text.decode(bytes));
                return Promise.resolve("confirmed");
              },
              close() {
                /* synthetic session has no resources */
              },
            });
          },
          authenticateTarget(wanted, bytes) {
            if (wanted.user !== target.user || passwords.get(wanted.host) !== text.decode(bytes)) {
              return Promise.resolve(undefined);
            }
            events.push("authenticate_new_password");
            return Promise.resolve({
              currentUser: () => Promise.resolve(wanted),
              selectOne: () => Promise.resolve(1),
              close() {
                /* synthetic login */
              },
            });
          },
          close() {
            /* synthetic route */
          },
        });
      },
    };
    const dbaItem = ItemRef.onePassword({ ...vault, vaultId: "d".repeat(26) }, "c".repeat(26));
    if (!dbaItem) {
      throw new Error("fixture DBA ref malformed");
    }
    const profile: DatabaseProfile = {
      endpoint,
      dba,
      target,
      privateRecoveryVault: vault,
      applicationSchemas: ["fixture"],
      dbaCredential: { snapshot: { ref: dbaItem, revision: 1 }, fieldId: "password" },
    };
    let plannedShare: NativeShareSelection | undefined;
    const workflow = new DatabaseWorkflow(db, {
      resolveDba(_credential, lease) {
        return Promise.resolve(
          SecretHandle.create(encoder.encode(dbaPassword), lease, "authenticate_dba"),
        );
      },
      async resolveStaged(credential, lease) {
        const resolved = await adapter.recoverySecret(credential.snapshot, lease);
        if (!resolved.ok) {
          return;
        }
        return {
          snapshot: credential.snapshot,
          fieldId: "password",
          privacy: "confirmed_private_recovery_vault",
          account: target,
          endpoint,
          handle: resolved.value,
        };
      },
      handoffReady(credential, lease) {
        return plannedShare
          ? checkRecoveryHandoff(adapter, share, plannedShare, credential, lease)
          : Promise.resolve(undefined);
      },
    });

    const savePlan = saveNewPlan(adapter, draft, {
      kind: "private_recovery",
      profile,
      inspectOperationId: inspect.operationId,
      checkPrivateVault: () => Promise.resolve(true),
    });
    expect(await run(uninspected, savePlan)).toMatchObject({
      outcome: { code: "database_preflight_failed" },
    });
    expect(await run(inspect, inspectDatabasePlan(workflow, profile))).toMatchObject({
      outcome: { state: "inspected" },
    });
    const unacknowledged = await run(save, savePlan);
    expect(unacknowledged).toMatchObject({ outcome: { state: "unknown", stage: "save" } });
    expect(await worker.run(save, caller)).toEqual(unacknowledged);
    const recovered = await worker.reconcileSave(save, caller);
    expect(recovered).toMatchObject({ outcome: { state: "saved", evidence: "reconciled" } });
    frames.push(recovered);
    const snapshot = journal.confirmedSnapshot(save.operationId, "saved", caller);
    if (!snapshot) {
      throw new Error("private save was not journaled");
    }
    const destination = {
      snapshot,
      mailbox: inbox,
      ttlSeconds: SHARE_TTL_SECONDS,
      viewLimit: 1,
      routeId,
      origin: {
        kind: "private_recovery",
        rotationOperation: rotate.operationId,
      },
    } as const;
    expect(await run(premature, shareRecipientPlan(premature, adapter, destination))).toMatchObject(
      { outcome: { code: "recovery_not_confirmed" } },
    );
    plannedShare = destination;
    const sharePlan = shareRecipientPlan(share, adapter, destination);
    if (typeof sharePlan === "string") {
      throw new Error(sharePlan);
    }
    const recovery: DatabaseRecovery = {
      snapshot,
      fieldId: "password",
      saveOperationId: save.operationId,
      inspectOperationId: inspect.operationId,
      handoffPlanDigest: sharePlan.target.digest,
    };
    expect(await run(rotate, rotateDatabasePlan(workflow, profile, recovery))).toMatchObject({
      outcome: { state: "rotated_and_verified" },
    });
    expect(passwords.get(target.host)).not.toBe("synthetic-old-exact-row");
    expect(passwords.get(otherHost)).toBe("synthetic-other-row");
    expect(
      await run(
        wrongHandoff,
        shareRecipientPlan(wrongHandoff, adapter, {
          ...destination,
          routeId: "different-local-route",
        }),
      ),
    ).toMatchObject({ outcome: { code: "recovery_not_confirmed" } });
    expect(
      await run(
        relabeledRecovery,
        shareRecipientPlan(relabeledRecovery, adapter, {
          ...destination,
          origin: { kind: "existing" },
        }),
      ),
    ).toMatchObject({ outcome: { state: "refused" } });
    expect(issuedShare).toBeUndefined();
    expect(await run(share, sharePlan)).toMatchObject({
      outcome: {
        state: "share_created",
        transport: "accepted",
        recipient: "unobservable",
        ttlSeconds: 3600,
      },
    });
    expect(confirmations).toEqual([
      "inspect_database:execute",
      "save_new:execute",
      "save_new:reconcile_save",
      "rotate_database:execute",
      "share_recipient:execute",
    ]);
    expect(events).toEqual([
      "save_private",
      "rotate_exact_row",
      "authenticate_new_password",
      "link_created",
      "private_transport_accepted",
    ]);
    expect(issuedShare).toMatchObject({
      expireAfter: ItemShareDuration.OneHour,
      oneTimeOnly: true,
    });

    const nextRotation = request("rotate_database", "9");
    const reissuedShare = request("share_recipient", "a");
    const spare = ItemRef.onePassword(vault, "e".repeat(26));
    if (!spare) {
      throw new Error("fixture staged item ref malformed");
    }
    const nextSnapshot = { ref: spare, revision: 1 };
    const nextTarget = databaseTarget("rotate_database", profile, {
      ...recovery,
      snapshot: nextSnapshot,
    });
    if (!nextTarget) {
      throw new Error("fixture next rotation scope malformed");
    }
    let finalReads = 0;
    beforeProviderRead = () => {
      finalReads += 1;
      if (finalReads === 2) {
        const newer = journal.reserve(nextRotation, caller, {
          targetDigest: nextTarget.digest,
          mutationKey: databaseMutationKey(endpoint.serverId, target.user, target.host),
        });
        if ("outcome" in newer || newer.dispatch(nextSnapshot)) {
          throw new Error("fixture could not dispatch the newer rotation");
        }
        newer.finish({ state: "unknown" });
      }
    };
    expect(
      await run(reissuedShare, shareRecipientPlan(reissuedShare, adapter, destination)),
    ).toMatchObject({ outcome: { state: "refused", code: "scope_revoked" } });
    expect(finalReads).toBe(2);
    expect(shareCalls).toBe(1);

    const ordinaryVault = { ...vault, vaultId: "o".repeat(26) };
    let ordinaryCreates = 0;
    const relabeledAdapter = new OnePasswordAdapter(
      {
        items: {
          ...app.items,
          list() {
            journal.pinPrivateRecoveryVault(ordinaryVault);
            return Promise.resolve([]);
          },
          create() {
            ordinaryCreates += 1;
            return Promise.reject(new Error("a late private-vault transition should not write"));
          },
        },
      },
      {
        vault: ordinaryVault,
        purpose: "ordinary",
        checkBlacklist: () => Promise.resolve("clear"),
      },
    );
    expect(
      await run(
        request("save_new", "b"),
        saveNewPlan(relabeledAdapter, draft, {
          kind: "owner_input",
          read: () => Promise.resolve(encoder.encode(dbaPassword)),
        }),
      ),
    ).toMatchObject({ outcome: { state: "refused" } });
    expect(ordinaryCreates).toBe(0);

    function redeem(verifiedMailbox: string): boolean {
      if (
        viewed ||
        !issuedShare?.recipients?.some(
          (recipient) =>
            recipient.type === "Email" && recipient.parameters.email === verifiedMailbox,
        )
      ) {
        return false;
      }
      viewed = true;
      return true;
    }
    expect(redeem(wrongInbox)).toBe(false);
    expect(redeem(inbox)).toBe(true);
    expect(redeem(inbox)).toBe(false);
    const uplink = JSON.stringify(frames);
    const password = passwords.get(target.host);
    if (!password) {
      throw new Error("fixture rotation did not retain the confirmed value");
    }
    for (const canary of [
      password,
      dbaPassword,
      url,
      inbox,
      itemId,
      vault.vaultId,
      draft.title,
      target.host,
    ]) {
      expect(uplink).not.toContain(canary);
      expect(process.argv).not.toContain(canary);
    }
  } finally {
    journal.close();
    rmSync(directory, { force: true, recursive: true });
  }
});
