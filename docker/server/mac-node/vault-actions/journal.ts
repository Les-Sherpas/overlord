import { Database } from "bun:sqlite";
import { createHash } from "node:crypto";
import { closeSync, constants, fstatSync, lstatSync, openSync } from "node:fs";
import { dirname, isAbsolute } from "node:path";
import process from "node:process";
import type { ActionRequest, OperationId, Receipt, Refusal } from "./contract.ts";
import { isRefusal, parseActionRequest, receipt, SHARE_TTL_SECONDS } from "./contract.ts";
import type { ItemSnapshot, OnePasswordVault } from "./local.ts";
import { ItemRef } from "./local.ts";
import type { NativeCaller, NativeLease } from "./native.ts";

declare const mutationKeyBrand: unique symbol;
export type MutationKey = string & { readonly [mutationKeyBrand]: true };

function digest(parts: readonly (string | number)[]): string {
  return createHash("sha256").update(JSON.stringify(parts)).digest("hex");
}

export function saveMutationKey(vault: OnePasswordVault, title: string): MutationKey {
  return digest([
    "save_new",
    "1password",
    vault.accountId,
    vault.vaultId,
    title.trim().toLowerCase(),
  ]) as MutationKey;
}

export function shareMutationKey(snapshot: ItemSnapshot, recipient: string): MutationKey {
  const item = snapshot.ref.onePasswordIdentity();
  if (!item) {
    throw new TypeError("unsupported journal item");
  }
  // A revision or delivery-policy change is not evidence that an earlier link was never made.
  const at = recipient.lastIndexOf("@");
  const mailbox = recipient.slice(0, at + 1) + recipient.slice(at + 1).toLowerCase();
  return digest([
    "share_recipient",
    "1password",
    item.vault.accountId,
    item.vault.vaultId,
    item.itemId,
    mailbox,
  ]) as MutationKey;
}

export function databaseMutationKey(serverId: string, user: string, host: string): MutationKey {
  return digest(["rotate_database", serverId, user, host.toLowerCase()]) as MutationKey;
}

export interface JournalSelection {
  readonly targetDigest: string;
  readonly mutationKey?: MutationKey;
}

export interface SavedItemEvidence {
  readonly snapshot: ItemSnapshot;
  readonly title: string;
  readonly operationTag: string;
  readonly recoveryBinding?: string;
}

type ShareTransport = "not_attempted" | "unknown" | "accepted" | "delivered";
type JournalEnd =
  | { readonly state: "refused"; readonly code: Refusal }
  | { readonly state: "rotation_validation_failed" }
  | { readonly state: "unknown" };

export interface JournalOperation {
  readonly request: ActionRequest;
  readonly targetDigest: string;
  readonly mutationKey: MutationKey | undefined;
  dispatch(stagedSnapshot?: ItemSnapshot): Refusal | undefined;
  finish(outcome: JournalEnd): Receipt;
  /** Release a dispatch reservation only with an adapter-confirmed pre-call refusal. */
  refuseUnattempted(code: Refusal): Receipt;
  confirmInspection(fingerprint: string): Receipt;
  confirmSave(snapshot: ItemSnapshot, recoveryBinding?: string): Receipt;
  confirmRotation(snapshot: ItemSnapshot, handoffPlanDigest: string): Receipt;
  confirmShare(): Receipt;
  beginShareDelivery(): void;
  finishShare(transport: ShareTransport): Receipt;
}

interface JournalRow {
  caller_digest: string;
  request_digest: string;
  selection_digest: string;
  phase: "reserved" | "dispatched" | "share_checkpoint" | "finished";
  outcome:
    | "refused"
    | "inspected"
    | "saved"
    | "rotated_and_verified"
    | "rotation_validation_failed"
    | "unknown"
    | "share_created"
    | null;
  detail: string | null;
  binding_digest: string | null;
  account_id: string | null;
  vault_id: string | null;
  item_id: string | null;
  revision: number | null;
}

const hexDigest = /^[0-9a-f]{64}$/u;

function callerDigest(caller: NativeCaller): string {
  return digest([caller.owner, caller.role, caller.workspace, caller.session, caller.ticket]);
}

function refused(request: ActionRequest, code: Refusal): Receipt {
  return receipt(request, { state: "refused", code });
}

function shareReceipt(request: ActionRequest, transport: ShareTransport): Receipt {
  return receipt(request, {
    state: "share_created",
    ttlSeconds: SHARE_TTL_SECONDS,
    transport,
    recipient: "unobservable",
  });
}

function unknown(request: ActionRequest): Receipt {
  switch (request.action) {
    case "save_new":
      return receipt(request, { state: "unknown", stage: "save" });
    case "rotate_database":
      return receipt(request, { state: "unknown", stage: "rotate" });
    case "share_recipient":
      return receipt(request, { state: "unknown", stage: "create_share" });
    case "inspect_database":
      throw new Error("invalid journal transition");
  }
}

function enforcePrivateFile(path: string): void {
  if (!isAbsolute(path)) {
    throw new Error("journal requires an absolute private path");
  }
  const uid = process.getuid?.();
  const parent = lstatSync(dirname(path));
  if (
    uid === undefined ||
    !parent.isDirectory() ||
    parent.uid !== uid ||
    (parent.mode & 0o077) !== 0
  ) {
    throw new Error("journal requires a private owner directory");
  }
  const fd = openSync(
    path,
    constants.O_CREAT | constants.O_RDWR | constants.O_NOFOLLOW | constants.O_NONBLOCK,
    0o600,
  );
  try {
    const file = fstatSync(fd);
    if (!file.isFile() || file.uid !== uid || file.nlink !== 1 || (file.mode & 0o077) !== 0) {
      throw new Error("journal requires a private owner file");
    }
  } finally {
    closeSync(fd);
  }
}

function snapshotFields(snapshot: ItemSnapshot) {
  const item = snapshot.ref.onePasswordIdentity();
  if (!(item && Number.isSafeInteger(snapshot.revision)) || snapshot.revision < 1) {
    throw new TypeError("invalid journal snapshot");
  }
  return [item.vault.accountId, item.vault.vaultId, item.itemId, snapshot.revision] as const;
}

// A fresh handle may report reserved work as revoked and dispatched work as unknown.
// Opening never clears a lock or restarts work; only the original executor can publish
// completion. Journal calls are local-only; the authenticated caller owns status access.
export class VaultJournal {
  readonly #db: Database;
  readonly #enrollment: string;
  readonly #enrollmentId: string;
  readonly #active = new Set<OperationId>();

  constructor(path: string, enrollmentId: string) {
    if (enrollmentId.length === 0) {
      throw new Error("journal requires a pinned enrollment");
    }
    enforcePrivateFile(path);
    this.#enrollment = digest(["enrollment", enrollmentId]);
    this.#enrollmentId = enrollmentId;
    const db = new Database(path, { strict: true });
    try {
      db.exec(`
        PRAGMA busy_timeout = 1500;
        PRAGMA synchronous = EXTRA;
        PRAGMA trusted_schema = OFF;
      `);
      const macOs = process.platform === "darwin";
      if (macOs) {
        db.exec("PRAGMA fullfsync = ON");
      }
      db.exec("PRAGMA journal_mode = DELETE");
      if (
        db.query<{ journal_mode: string }, []>("PRAGMA journal_mode").get()?.journal_mode !==
          "delete" ||
        db.query<{ synchronous: number }, []>("PRAGMA synchronous").get()?.synchronous !== 3 ||
        (macOs && db.query<{ fullfsync: number }, []>("PRAGMA fullfsync").get()?.fullfsync !== 1)
      ) {
        throw new Error("durable journal unavailable");
      }
      db.transaction(() => {
        db.exec(`
          CREATE TABLE IF NOT EXISTS operations (
            enrollment TEXT NOT NULL, operation TEXT NOT NULL, request_digest TEXT NOT NULL,
            caller_digest TEXT NOT NULL, selection_digest TEXT NOT NULL, phase TEXT NOT NULL, outcome TEXT, detail TEXT,
            account_id TEXT, vault_id TEXT, item_id TEXT, revision INTEGER, rotation_snapshot TEXT, binding_digest TEXT,
            PRIMARY KEY (enrollment, operation)
          ) STRICT, WITHOUT ROWID;
          CREATE TABLE IF NOT EXISTS mutation_locks (
            enrollment TEXT NOT NULL, mutation_key TEXT NOT NULL, operation TEXT NOT NULL,
            PRIMARY KEY (enrollment, mutation_key)
          ) STRICT, WITHOUT ROWID;
          CREATE TABLE IF NOT EXISTS rotation_attempts (
            enrollment TEXT NOT NULL, staged_snapshot TEXT NOT NULL,
            PRIMARY KEY (enrollment, staged_snapshot)
          ) STRICT, WITHOUT ROWID;
          CREATE TABLE IF NOT EXISTS latest_rotations (
            enrollment TEXT NOT NULL, mutation_key TEXT NOT NULL, operation TEXT NOT NULL,
            PRIMARY KEY (enrollment, mutation_key), UNIQUE (enrollment, operation)
          ) STRICT, WITHOUT ROWID;
          CREATE TABLE IF NOT EXISTS private_recovery_vaults (
            enrollment TEXT NOT NULL, account_id TEXT NOT NULL, vault_id TEXT NOT NULL,
            PRIMARY KEY (enrollment, account_id, vault_id)
          ) STRICT, WITHOUT ROWID;
        `);
        if (
          !db
            .query("SELECT name FROM pragma_table_info('operations') WHERE name = 'binding_digest'")
            .get()
        ) {
          db.exec("ALTER TABLE operations ADD COLUMN binding_digest TEXT");
        }
      }).immediate();
    } catch (error) {
      db.close();
      throw error;
    }
    this.#db = db;
  }

  get enrollmentId(): string {
    return this.#enrollmentId;
  }

  pinPrivateRecoveryVault(vault: OnePasswordVault): void {
    this.#db
      .query("INSERT INTO private_recovery_vaults VALUES (?, ?, ?) ON CONFLICT DO NOTHING")
      .run(this.#enrollment, vault.accountId, vault.vaultId);
  }

  isPrivateRecoveryVault(vault: OnePasswordVault): boolean {
    return (
      this.#db
        .query(
          "SELECT 1 FROM private_recovery_vaults WHERE enrollment = ? AND account_id = ? AND vault_id = ?",
        )
        .get(this.#enrollment, vault.accountId, vault.vaultId) !== null
    );
  }

  close(): void {
    this.#active.clear();
    this.#db.close();
  }

  #row(id: OperationId): JournalRow | null {
    return this.#db
      .query<JournalRow, [string, string]>(
        `SELECT caller_digest, request_digest, selection_digest, phase, outcome, detail, binding_digest, account_id, vault_id, item_id, revision
       FROM operations WHERE enrollment = ? AND operation = ?`,
      )
      .get(this.#enrollment, id);
  }

  #requestDigest(request: ActionRequest): string {
    return digest([request.version, request.provider, request.action, request.selectionId]);
  }

  #existing(request: ActionRequest, row: JournalRow): Receipt {
    if (row.request_digest !== this.#requestDigest(request)) {
      return refused(request, "operation_conflict");
    }
    if (row.phase === "reserved" || row.phase === "dispatched") {
      if (this.#active.has(request.operationId)) {
        return receipt(request, { state: "running" });
      }
      return row.phase === "reserved" ? refused(request, "scope_revoked") : unknown(request);
    }
    switch (row.outcome) {
      case "refused":
        if (isRefusal(row.detail)) {
          return refused(request, row.detail);
        }
        break;
      case "inspected":
      case "rotated_and_verified":
      case "rotation_validation_failed":
        return receipt(request, { state: row.outcome });
      case "saved":
        if (row.detail === "provider_receipt" || row.detail === "reconciled") {
          return receipt(request, { state: row.outcome, evidence: row.detail });
        }
        break;
      case "unknown":
        return unknown(request);
      case "share_created":
        if (
          row.detail === "not_attempted" ||
          row.detail === "unknown" ||
          row.detail === "accepted" ||
          row.detail === "delivered"
        ) {
          return shareReceipt(request, row.detail);
        }
    }
    throw new Error("invalid journal outcome");
  }

  status(request: ActionRequest, caller: NativeCaller): Receipt | undefined {
    const row = this.#row(request.operationId);
    return row?.caller_digest === callerDigest(caller) ? this.#existing(request, row) : undefined;
  }

  interrupted(request: ActionRequest, caller: NativeCaller): Receipt | undefined {
    const row = this.#row(request.operationId);
    if (!row || row.caller_digest !== callerDigest(caller)) {
      return;
    }
    if (row.request_digest !== this.#requestDigest(request)) {
      return refused(request, "operation_conflict");
    }
    this.#active.delete(request.operationId);
    return this.#existing(request, row);
  }

  confirmedInspection(
    id: OperationId,
    targetDigest: string,
    caller: NativeCaller,
  ): string | undefined {
    const row = this.#row(id);
    if (
      row?.phase !== "finished" ||
      row.outcome !== "inspected" ||
      row.caller_digest !== callerDigest(caller) ||
      row.selection_digest !== digest([targetDigest, ""]) ||
      !row.detail ||
      !hexDigest.test(row.detail)
    ) {
      return;
    }
    return row.detail;
  }

  confirmedSnapshot(
    id: OperationId,
    state: "saved" | "rotated_and_verified",
    caller: NativeCaller,
  ): ItemSnapshot | undefined {
    const row = this.#row(id);
    if (
      row?.phase !== "finished" ||
      row.caller_digest !== callerDigest(caller) ||
      row.outcome !== state ||
      !row.account_id ||
      !row.vault_id ||
      !row.item_id ||
      !row.revision
    ) {
      return;
    }
    const ref = ItemRef.onePassword(
      { accountId: row.account_id, vaultId: row.vault_id },
      row.item_id,
    );
    return ref ? { ref, revision: row.revision } : undefined;
  }

  #confirmedBoundSnapshot(
    id: OperationId,
    state: "saved" | "rotated_and_verified",
    snapshot: ItemSnapshot,
    binding: string,
    caller: NativeCaller,
  ): boolean {
    const row = this.#row(id);
    const item = snapshot.ref.onePasswordIdentity();
    return (
      !!item &&
      hexDigest.test(binding) &&
      row?.phase === "finished" &&
      row.outcome === state &&
      row.caller_digest === callerDigest(caller) &&
      row.binding_digest === binding &&
      row.account_id === item.vault.accountId &&
      row.vault_id === item.vault.vaultId &&
      row.item_id === item.itemId &&
      row.revision === snapshot.revision
    );
  }

  confirmedRecovery(
    id: OperationId,
    snapshot: ItemSnapshot,
    recoveryBinding: string,
    caller: NativeCaller,
  ): boolean {
    return this.#confirmedBoundSnapshot(id, "saved", snapshot, recoveryBinding, caller);
  }

  confirmedRotation(
    id: OperationId,
    snapshot: ItemSnapshot,
    handoffPlanDigest: string,
    caller: NativeCaller,
  ): boolean {
    return (
      this.#confirmedBoundSnapshot(
        id,
        "rotated_and_verified",
        snapshot,
        handoffPlanDigest,
        caller,
      ) &&
      this.#db
        .query("SELECT 1 FROM latest_rotations WHERE enrollment = ? AND operation = ?")
        .get(this.#enrollment, id) !== null
    );
  }

  // Accept evidence only from the approved SDK's exact-tag reconciliation path
  // after fresh approval. Reconciliation never calls, or authorizes calling, a write.
  reconcileSave(lease: NativeLease, evidence: SavedItemEvidence): Receipt {
    const { request } = lease;
    const failure = lease.failure();
    if (failure) {
      return refused(request, failure);
    }
    if (
      lease.enrollment.enrollmentId !== this.#enrollmentId ||
      lease.intent !== "reconcile_save" ||
      request.action !== "save_new" ||
      request.provider !== "1password"
    ) {
      return refused(request, "unauthorized");
    }
    const identity = evidence.snapshot.ref.onePasswordIdentity();
    const binding = evidence.recoveryBinding;
    if (
      !identity ||
      evidence.snapshot.revision !== 1 ||
      evidence.operationTag !== `overlord-vault-op-${request.operationId}` ||
      (binding !== undefined && !hexDigest.test(binding))
    ) {
      return refused(request, "reconciliation_required");
    }
    const key = saveMutationKey(identity.vault, evidence.title);
    const id = request.operationId;
    return this.#db
      .transaction(() => {
        const revoked = lease.failure();
        if (revoked) {
          return refused(request, revoked);
        }
        if (this.#active.has(id)) {
          return refused(request, "reconciliation_required");
        }
        const reconciled = this.#db
          .query(`UPDATE operations SET phase = 'finished', outcome = 'saved', detail = 'reconciled',
        account_id = ?, vault_id = ?, item_id = ?, revision = ?, binding_digest = ?
        WHERE enrollment = ? AND operation = ?
        AND request_digest = ? AND caller_digest = ? AND selection_digest = ?
        AND (phase = 'dispatched' OR (phase = 'finished' AND outcome = 'unknown'))
        AND EXISTS (SELECT 1 FROM mutation_locks AS lock
          WHERE lock.enrollment = operations.enrollment AND lock.operation = operations.operation
          AND lock.mutation_key = ?)`)
          .run(
            ...snapshotFields(evidence.snapshot),
            binding ?? null,
            this.#enrollment,
            id,
            this.#requestDigest(request),
            callerDigest(lease.caller),
            digest([lease.targetDigest, key]),
            key,
          );
        if (reconciled.changes !== 1) {
          return refused(request, "reconciliation_required");
        }
        return receipt(request, { state: "saved", evidence: "reconciled" });
      })
      .immediate();
  }

  reserve(
    input: ActionRequest,
    caller: NativeCaller,
    { targetDigest, mutationKey }: JournalSelection,
  ): JournalOperation | Receipt {
    const request = parseActionRequest(input);
    if (!request) {
      throw new TypeError("invalid journal request");
    }
    if (
      !hexDigest.test(targetDigest) ||
      (request.action === "inspect_database"
        ? mutationKey !== undefined
        : !(mutationKey && hexDigest.test(mutationKey)))
    ) {
      return refused(request, "invalid_selection");
    }
    const id = request.operationId;
    const selection = digest([targetDigest, mutationKey ?? ""]);
    const existing = this.#db
      .transaction(() => {
        const owner = callerDigest(caller);
        const changed = this.#db
          .query(`INSERT INTO operations (enrollment, operation, request_digest, caller_digest, selection_digest, phase)
         VALUES (?, ?, ?, ?, ?, 'reserved') ON CONFLICT DO NOTHING`)
          .run(this.#enrollment, id, this.#requestDigest(request), owner, selection);
        if (changed.changes === 1) {
          return;
        }
        const found = this.#db
          .query<{ selection_digest: string; caller_digest: string }, [string, string]>(
            "SELECT selection_digest, caller_digest FROM operations WHERE enrollment = ? AND operation = ?",
          )
          .get(this.#enrollment, id);
        if (found?.caller_digest !== owner) {
          return refused(request, "unauthorized");
        }
        if (found.selection_digest !== selection) {
          return refused(request, "operation_conflict");
        }
        return this.status(request, caller) ?? refused(request, "storage_unavailable");
      })
      .immediate();
    if (existing) {
      return existing;
    }
    this.#active.add(id);

    const assertActive = () => {
      if (!this.#active.has(id)) {
        throw new Error("journal operation closed");
      }
    };
    const assertChanged = (changes: number) => {
      if (changes !== 1) {
        throw new Error("invalid journal transition");
      }
    };
    const release = () => {
      if (!mutationKey) {
        return;
      }
      assertChanged(
        this.#db
          .query(
            "DELETE FROM mutation_locks WHERE enrollment = ? AND mutation_key = ? AND operation = ?",
          )
          .run(this.#enrollment, mutationKey, id).changes,
      );
    };
    const finalize = (commit: () => Receipt): Receipt => {
      assertActive();
      const result = this.#db.transaction(commit).immediate();
      this.#active.delete(id);
      return result;
    };
    const confirmSnapshot = (
      snapshot: ItemSnapshot,
      state: "saved" | "rotated_and_verified",
      binding?: string,
    ) => {
      const fields = snapshotFields(snapshot);
      if (binding !== undefined && !hexDigest.test(binding)) {
        throw new Error("invalid journal binding");
      }
      return finalize(() => {
        const detail = state === "saved" ? "provider_receipt" : null;
        assertChanged(
          this.#db
            .query(`UPDATE operations SET phase = 'finished', outcome = ?, detail = ?,
          account_id = ?, vault_id = ?, item_id = ?, revision = ?, binding_digest = ?
          WHERE enrollment = ? AND operation = ? AND phase = 'dispatched' AND rotation_snapshot IS ?`)
            .run(
              state,
              detail,
              ...fields,
              binding ?? null,
              this.#enrollment,
              id,
              state === "saved" ? null : digest(fields),
            ).changes,
        );
        // A successful save still owns its title: another attempt may have already observed it absent.
        if (state === "rotated_and_verified") {
          release();
        }
        return state === "saved"
          ? receipt(request, { state, evidence: "provider_receipt" })
          : receipt(request, { state });
      });
    };

    return Object.freeze({
      request,
      targetDigest,
      mutationKey,
      dispatch: (stagedSnapshot?: ItemSnapshot): Refusal | undefined => {
        assertActive();
        if (!mutationKey) {
          throw new Error("read-only journal operation");
        }
        if ((request.action === "rotate_database") !== (stagedSnapshot !== undefined)) {
          return "recovery_not_confirmed";
        }
        const staged = stagedSnapshot ? digest(snapshotFields(stagedSnapshot)) : null;
        return this.#db
          .transaction(() => {
            if (this.#row(id)?.phase !== "reserved") {
              return "operation_conflict" as const;
            }
            const locked = this.#db
              .query(`INSERT INTO mutation_locks (enrollment, mutation_key, operation)
            VALUES (?, ?, ?) ON CONFLICT DO NOTHING`)
              .run(this.#enrollment, mutationKey, id);
            if (locked.changes !== 1) {
              const holder =
                request.action === "save_new" &&
                this.#db
                  .query<{ outcome: JournalRow["outcome"] }, [string, string]>(`
                    SELECT op.outcome FROM mutation_locks AS lock
                    JOIN operations AS op ON op.enrollment = lock.enrollment AND op.operation = lock.operation
                    WHERE lock.enrollment = ? AND lock.mutation_key = ?`)
                  .get(this.#enrollment, mutationKey);
              return holder && holder.outcome === "saved"
                ? ("item_exists" as const)
                : ("reconciliation_required" as const);
            }
            if (staged) {
              const claimed = this.#db
                .query("INSERT INTO rotation_attempts VALUES (?, ?) ON CONFLICT DO NOTHING")
                .run(this.#enrollment, staged);
              if (claimed.changes !== 1) {
                release();
                return "reconciliation_required" as const;
              }
              this.#db
                .query(`INSERT INTO latest_rotations (enrollment, mutation_key, operation)
                  VALUES (?, ?, ?) ON CONFLICT (enrollment, mutation_key)
                  DO UPDATE SET operation = excluded.operation`)
                .run(this.#enrollment, mutationKey, id);
            }
            assertChanged(
              this.#db
                .query(
                  "UPDATE operations SET phase = 'dispatched', rotation_snapshot = ? WHERE enrollment = ? AND operation = ?",
                )
                .run(staged, this.#enrollment, id).changes,
            );
            return undefined;
          })
          .immediate();
      },
      finish: (outcome: JournalEnd) =>
        finalize(() => {
          const { state } = outcome;
          const detail = state === "refused" ? outcome.code : null;
          let phase: "reserved" | "dispatched";
          switch (state) {
            case "refused":
              if (!isRefusal(outcome.code)) {
                throw new Error("invalid journal refusal");
              }
              phase = "reserved";
              break;
            case "rotation_validation_failed":
              if (request.action !== "rotate_database") {
                throw new Error("invalid journal rotation");
              }
              phase = "dispatched";
              break;
            case "unknown":
              if (!mutationKey) {
                throw new Error("invalid journal unknown");
              }
              phase = "dispatched";
              break;
            default:
              throw new Error("invalid journal outcome");
          }
          assertChanged(
            this.#db
              .query(`UPDATE operations SET phase = 'finished', outcome = ?, detail = ?
          WHERE enrollment = ? AND operation = ? AND phase = ?`)
              .run(state, detail, this.#enrollment, id, phase).changes,
          );
          return state === "unknown" ? unknown(request) : receipt(request, outcome);
        }),
      refuseUnattempted: (code: Refusal) =>
        finalize(() => {
          if (
            !isRefusal(code) ||
            (request.action !== "save_new" && request.action !== "share_recipient")
          ) {
            throw new Error("invalid unattempted mutation refusal");
          }
          assertChanged(
            this.#db
              .query(`UPDATE operations SET phase = 'finished', outcome = 'refused', detail = ?
                WHERE enrollment = ? AND operation = ? AND phase = 'dispatched'`)
              .run(code, this.#enrollment, id).changes,
          );
          release();
          return refused(request, code);
        }),
      confirmInspection: (fingerprint: string) =>
        finalize(() => {
          if (request.action !== "inspect_database" || !hexDigest.test(fingerprint)) {
            throw new Error("invalid journal inspection");
          }
          assertChanged(
            this.#db
              .query(`UPDATE operations SET phase = 'finished', outcome = 'inspected', detail = ?
          WHERE enrollment = ? AND operation = ? AND phase = 'reserved'`)
              .run(fingerprint, this.#enrollment, id).changes,
          );
          return receipt(request, { state: "inspected" });
        }),
      confirmSave: (snapshot: ItemSnapshot, recoveryBinding?: string) => {
        if (request.action !== "save_new" || request.provider !== snapshot.ref.provider) {
          throw new Error("invalid journal save");
        }
        return confirmSnapshot(snapshot, "saved", recoveryBinding);
      },
      confirmRotation: (snapshot: ItemSnapshot, handoffPlanDigest: string) => {
        if (
          request.action !== "rotate_database" ||
          request.provider !== snapshot.ref.provider ||
          !hexDigest.test(handoffPlanDigest)
        ) {
          throw new Error("invalid journal rotation");
        }
        return confirmSnapshot(snapshot, "rotated_and_verified", handoffPlanDigest);
      },
      confirmShare: () => {
        assertActive();
        if (request.action !== "share_recipient") {
          throw new Error("invalid journal share");
        }
        assertChanged(
          this.#db
            .query(`UPDATE operations SET phase = 'share_checkpoint', outcome = 'share_created', detail = 'not_attempted'
          WHERE enrollment = ? AND operation = ? AND phase = 'dispatched'`)
            .run(this.#enrollment, id).changes,
        );
        return shareReceipt(request, "not_attempted");
      },
      beginShareDelivery: () => {
        assertActive();
        assertChanged(
          this.#db
            .query(`UPDATE operations SET detail = 'unknown'
          WHERE enrollment = ? AND operation = ? AND phase = 'share_checkpoint' AND detail = 'not_attempted'`)
            .run(this.#enrollment, id).changes,
        );
      },
      finishShare: (transport: ShareTransport) =>
        finalize(() => {
          if (
            transport !== "not_attempted" &&
            transport !== "unknown" &&
            transport !== "accepted" &&
            transport !== "delivered"
          ) {
            throw new Error("invalid journal transport");
          }
          assertChanged(
            this.#db
              .query(`UPDATE operations SET phase = 'finished', detail = ?
          WHERE enrollment = ? AND operation = ? AND phase = 'share_checkpoint' AND detail = ?`)
              .run(
                transport,
                this.#enrollment,
                id,
                transport === "not_attempted" ? "not_attempted" : "unknown",
              ).changes,
          );
          if (transport !== "unknown") {
            release();
          }
          return shareReceipt(request, transport);
        }),
    });
  }
}
