import { createHash } from "node:crypto";
import type { OperationId, Receipt, Refusal } from "./contract.ts";
import type { JournalOperation, VaultJournal } from "./journal.ts";
import { databaseMutationKey } from "./journal.ts";
import type { ItemSnapshot, OnePasswordVault, SecretHandle } from "./local.ts";
import type { NativeLease, NativeTarget } from "./native.ts";
import { nativeTarget } from "./native.ts";

export interface DatabasePrincipal {
  readonly user: string;
  readonly host: string;
}

export interface DatabaseEndpoint {
  readonly dnsName: string;
  readonly port: number;
  readonly serverId: string;
  readonly serverVersion: string;
  readonly tlsIdentity: string;
  readonly tlsTrustProfile: string;
  readonly headscaleRoute: string;
  readonly clientBuild: string;
  readonly credentialSafetyProfile: string;
}

export interface DatabaseCredential {
  readonly snapshot: ItemSnapshot;
  readonly fieldId: string;
}

export interface DatabaseProfile {
  readonly endpoint: DatabaseEndpoint;
  readonly dba: DatabasePrincipal;
  readonly target: DatabasePrincipal;
  readonly dbaCredential: DatabaseCredential;
  readonly privateRecoveryVault: OnePasswordVault;
  readonly applicationSchemas: readonly string[];
}

export interface DatabaseRecovery extends DatabaseCredential {
  readonly saveOperationId: OperationId;
  readonly inspectOperationId: OperationId;
  /** Digest of the checked local provider recipient/transport policy selection. */
  readonly handoffPlanDigest: string;
}

export interface DatabaseRouteEvidence {
  readonly endpoint: DatabaseEndpoint;
  readonly deviceId: string;
  readonly route: "direct_native_headscale";
  readonly tls: "verified_before_authentication";
  readonly credentials: "protected_from_query_audit_replication_and_diagnostics";
}

export interface DatabaseGrant {
  // The trusted client normalizes raw grants (including PUBLIC and role expansion).
  // Schema names must denote exact, concrete schemas. Wildcards and unmodeled
  // privileges are not dropped: they make the account ineligible.
  readonly privilege: "SELECT" | "SHOW VIEW" | "USAGE" | "other";
  readonly scope:
    | { readonly kind: "global" }
    | { readonly kind: "schema"; readonly schema: string }
    | {
        readonly kind: "table";
        readonly schema: string;
        readonly table: string;
        readonly columns: readonly string[];
      };
  readonly grantOption: boolean;
}

export interface DatabaseRole {
  readonly name: string;
  readonly adminOption: boolean;
  readonly activeByDefault: boolean;
}

export interface DatabaseRestrictions {
  readonly tls: "required" | "x509" | "none";
  readonly cipher: string | null;
  readonly issuer: string | null;
  readonly subject: string | null;
  readonly locked: boolean;
  readonly maxQueriesPerHour: number;
  readonly maxUpdatesPerHour: number;
  readonly maxConnectionsPerHour: number;
  readonly maxUserConnections: number;
  readonly maxStatementTimeMs: number;
  readonly expiryDays: number | null;
}

export interface DatabaseAccountInspection {
  readonly principal: DatabasePrincipal;
  readonly authMethods: readonly string[];
  readonly effectiveGrants: readonly DatabaseGrant[];
  readonly roles: readonly DatabaseRole[];
  readonly restrictions: DatabaseRestrictions;
  readonly passwordChange: "verified_preserving_method_for_current_actor" | "unsupported";
}

export interface DatabaseLogin {
  /** The authenticated server value from CURRENT_USER(), not the supplied login. */
  currentUser(signal: AbortSignal): Promise<DatabasePrincipal | undefined>;
  selectOne(signal: AbortSignal): Promise<1 | undefined>;
  close(): void;
}

export interface DatabaseAdminSession {
  currentUser(signal: AbortSignal): Promise<DatabasePrincipal | undefined>;
  /** Exact host-qualified row, effective grants, auth and restrictions. Undefined if ambiguous or partially observable. */
  inspectAccount(
    account: DatabasePrincipal,
    signal: AbortSignal,
  ): Promise<DatabaseAccountInspection | undefined>;
  /** Fixed password-only method on this session, guarded by the matching preflight account fingerprint. */
  changePassword(
    account: DatabasePrincipal,
    password: Uint8Array,
    baseline: string,
    signal: AbortSignal,
  ): Promise<"confirmed" | "unconfirmed">;
  close(): void;
}

export interface CredentialFreeDatabaseConnection {
  readonly evidence: DatabaseRouteEvidence;
  authenticateDba(
    account: DatabasePrincipal,
    secret: Uint8Array,
    signal: AbortSignal,
  ): Promise<DatabaseAdminSession | undefined>;
  authenticateTarget(
    account: DatabasePrincipal,
    secret: Uint8Array,
    signal: AbortSignal,
  ): Promise<DatabaseLogin | undefined>;
  close(): void;
}

// A production adapter must establish this evidence on the very connection it
// will authenticate. It cannot inherit login configuration, expose SQL/streams,
// fall back to another route, retry or use generic host execution. DatabaseWorkflow
// has no adapter by default; a boolean config flag cannot install one.
export interface DatabaseClientPort {
  connectWithoutCredentials(
    endpoint: DatabaseEndpoint,
    signal: AbortSignal,
  ): Promise<CredentialFreeDatabaseConnection | undefined>;
}

export interface PrivateStagedSecret {
  readonly snapshot: ItemSnapshot;
  readonly fieldId: string;
  readonly privacy: "confirmed_private_recovery_vault";
  /** The staged item's provider-verified login metadata, not defaults filled from the DB profile. */
  readonly account: DatabasePrincipal;
  readonly endpoint: Pick<DatabaseEndpoint, "dnsName" | "port">;
  readonly handle: SecretHandle;
}

export interface DatabaseSecretSource {
  resolveDba(credential: DatabaseCredential, lease: NativeLease): Promise<SecretHandle | undefined>;
  resolveStaged(
    credential: DatabaseRecovery,
    lease: NativeLease,
  ): Promise<PrivateStagedSecret | undefined>;
  /** Preflight the exact handoff plan without creating a share or delivering anything. */
  handoffReady(
    credential: DatabaseRecovery,
    lease: NativeLease,
  ): Promise<"confirmed_ready" | undefined>;
}

type DatabaseActionKind = "inspect_database" | "rotate_database";

export type DatabaseAction = {
  readonly profile: DatabaseProfile;
  readonly lease: NativeLease;
  readonly operation: JournalOperation;
} & (
  | { readonly kind: "inspect_database" }
  | {
      readonly kind: "rotate_database";
      readonly recovery: DatabaseRecovery;
      readonly journal: VaultJournal;
    }
);

function endpointFields(endpoint: DatabaseEndpoint): readonly (string | number)[] {
  return [
    endpoint.dnsName,
    endpoint.port,
    endpoint.serverId,
    endpoint.serverVersion,
    endpoint.tlsIdentity,
    endpoint.tlsTrustProfile,
    endpoint.headscaleRoute,
    endpoint.clientBuild,
    endpoint.credentialSafetyProfile,
  ];
}

export function recoveryDatabaseKey(profile: DatabaseProfile): string {
  const { endpoint, target, privateRecoveryVault } = profile;
  return createHash("sha256")
    .update(
      JSON.stringify([
        "database_recovery",
        ...endpointFields(endpoint),
        target.user,
        target.host,
        privateRecoveryVault.accountId,
        privateRecoveryVault.vaultId,
      ]),
    )
    .digest("hex");
}

const systemSchemas = {
  information_schema: true,
  mysql: true,
  performance_schema: true,
  sys: true,
};

function applicationSchemaName(schema: string): boolean {
  return (
    !!schema &&
    schema === schema.trim() &&
    !/[%\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(schema) &&
    !Object.hasOwn(systemSchemas, schema.toLowerCase())
  );
}

function samePrincipal(
  actual: DatabasePrincipal | undefined,
  expected: DatabasePrincipal,
): boolean {
  return actual?.user === expected.user && actual.host === expected.host;
}

function sameSnapshot(actual: ItemSnapshot | undefined, expected: ItemSnapshot): boolean {
  const a = actual?.ref.onePasswordIdentity();
  const b = expected.ref.onePasswordIdentity();
  return (
    !!a &&
    !!b &&
    actual?.revision === expected.revision &&
    a.itemId === b.itemId &&
    a.vault.accountId === b.vault.accountId &&
    a.vault.vaultId === b.vault.vaultId
  );
}

export function databaseTarget(
  action: DatabaseActionKind,
  profile: DatabaseProfile,
  recovery?: DatabaseRecovery,
): NativeTarget | undefined {
  const { endpoint, dba, target, privateRecoveryVault, dbaCredential, applicationSchemas } =
    profile;
  const dbaItem = dbaCredential.snapshot.ref.onePasswordIdentity();
  const recoveryItem = recovery?.snapshot.ref.onePasswordIdentity();
  if (
    !(dbaItem && dbaCredential.fieldId && Number.isSafeInteger(dbaCredential.snapshot.revision)) ||
    dbaCredential.snapshot.revision < 1 ||
    endpointFields(endpoint).some((field) => field === "") ||
    !Number.isInteger(endpoint.port) ||
    endpoint.port < 1 ||
    endpoint.port > 65_535 ||
    !dba.user ||
    !dba.host ||
    !target.user ||
    !target.host ||
    samePrincipal(dba, target) ||
    !privateRecoveryVault.accountId ||
    !privateRecoveryVault.vaultId ||
    !applicationSchemas?.length ||
    !applicationSchemas.every(applicationSchemaName) ||
    new Set(applicationSchemas).size !== applicationSchemas.length ||
    (action === "rotate_database" ? !(recovery && recoveryItem) : recovery !== undefined)
  ) {
    return;
  }
  if (
    recovery &&
    (!recoveryItem ||
      recoveryItem.vault.accountId !== privateRecoveryVault.accountId ||
      recoveryItem.vault.vaultId !== privateRecoveryVault.vaultId ||
      !recovery.fieldId ||
      !Number.isSafeInteger(recovery.snapshot.revision) ||
      recovery.snapshot.revision < 1 ||
      !/^[0-9a-f]{64}$/u.test(recovery.handoffPlanDigest) ||
      (recoveryItem.itemId === dbaItem.itemId &&
        recoveryItem.vault.accountId === dbaItem.vault.accountId &&
        recoveryItem.vault.vaultId === dbaItem.vault.vaultId))
  ) {
    return;
  }
  const approvedSchemas = JSON.stringify([...applicationSchemas].sort());
  if (approvedSchemas.length > 512) {
    return;
  }
  return nativeTarget(action, "1password", [
    ["DB DNS name", endpoint.dnsName],
    ["DB port", endpoint.port],
    ["DB server identity", endpoint.serverId],
    ["DB version", endpoint.serverVersion],
    ["TLS identity", endpoint.tlsIdentity],
    ["TLS trust profile", endpoint.tlsTrustProfile],
    ["Headscale route", endpoint.headscaleRoute],
    ["Native client build", endpoint.clientBuild],
    ["Credential-safety policy", endpoint.credentialSafetyProfile],
    ["Expected DBA user", dba.user],
    ["Expected DBA host", dba.host],
    ["Target user", target.user],
    ["Target account host", target.host],
    ["Allowed application schemas", approvedSchemas],
    ["DBA provider account", dbaItem.vault.accountId],
    ["DBA vault", dbaItem.vault.vaultId],
    ["DBA item", dbaItem.itemId],
    ["DBA revision", dbaCredential.snapshot.revision],
    ["DBA field", dbaCredential.fieldId],
    ["Private recovery provider account", privateRecoveryVault.accountId],
    ["Private recovery vault", privateRecoveryVault.vaultId],
    ...(recovery && recoveryItem
      ? ([
          ["Staged item", recoveryItem.itemId],
          ["Staged revision", recovery.snapshot.revision],
          ["Staged field", recovery.fieldId],
          ["Confirmed private save operation", recovery.saveOperationId],
          ["Confirmed account check", recovery.inspectOperationId],
          ["Recipient handoff policy", recovery.handoffPlanDigest],
        ] as const)
      : []),
  ]);
}

function routeMatches(
  conn: CredentialFreeDatabaseConnection,
  endpoint: DatabaseEndpoint,
  lease: NativeLease,
): boolean {
  const { evidence } = conn;
  const observed = endpointFields(evidence.endpoint);
  return (
    evidence.deviceId === lease.enrollment.headscaleDeviceId &&
    evidence.route === "direct_native_headscale" &&
    evidence.tls === "verified_before_authentication" &&
    evidence.credentials === "protected_from_query_audit_replication_and_diagnostics" &&
    endpointFields(endpoint).every((field, index) => field === observed[index])
  );
}

export function databaseAccountFingerprint(
  view: DatabaseAccountInspection | undefined,
  target: DatabasePrincipal,
  applicationSchemas: readonly string[],
): string | undefined {
  if (
    !(view && samePrincipal(view.principal, target)) ||
    view.passwordChange !== "verified_preserving_method_for_current_actor" ||
    view.authMethods.length !== 1 ||
    view.authMethods[0] !== "mysql_native_password" ||
    !view.effectiveGrants.length
  ) {
    return;
  }
  const r = view.restrictions;
  const limits = [
    r.maxQueriesPerHour,
    r.maxUpdatesPerHour,
    r.maxConnectionsPerHour,
    r.maxUserConnections,
    r.maxStatementTimeMs,
  ];
  if (
    r.locked ||
    (r.tls !== "required" && r.tls !== "x509") ||
    view.roles.some((role) => role.adminOption || !role.name) ||
    limits.some((limit) => !Number.isFinite(limit) || limit < 0) ||
    (r.expiryDays !== null && (!Number.isSafeInteger(r.expiryDays) || r.expiryDays < 0))
  ) {
    return;
  }
  const grants = [];
  let hasSelect = false;
  for (const grant of view.effectiveGrants) {
    const scope = grant.scope;
    if (
      grant.grantOption ||
      ((grant.privilege === "SELECT" || grant.privilege === "SHOW VIEW") &&
        (scope.kind === "global" ||
          !applicationSchemaName(scope.schema) ||
          !applicationSchemas.includes(scope.schema)))
    ) {
      return;
    }
    switch (grant.privilege) {
      case "SELECT":
        hasSelect = true;
        break;
      case "SHOW VIEW":
      case "USAGE":
        break;
      default:
        return;
    }
    switch (scope.kind) {
      case "global":
        grants.push(JSON.stringify([grant.privilege, scope.kind]));
        break;
      case "schema":
        grants.push(JSON.stringify([grant.privilege, scope.kind, scope.schema]));
        break;
      case "table":
        grants.push(
          JSON.stringify([
            grant.privilege,
            scope.kind,
            scope.schema,
            scope.table,
            [...scope.columns].sort(),
          ]),
        );
        break;
      default:
        return;
    }
  }
  if (!hasSelect) {
    return;
  }
  const roles = view.roles.map((role) => JSON.stringify([role.name, role.activeByDefault])).sort();
  return createHash("sha256")
    .update(
      JSON.stringify([
        target.user,
        target.host,
        grants.sort(),
        roles,
        view.authMethods,
        r.tls,
        r.cipher,
        r.issuer,
        r.subject,
        limits,
        r.expiryDays,
      ]),
    )
    .digest("hex");
}

function closeConnection(connection: { close(): void } | undefined): void {
  try {
    connection?.close();
  } catch {
    // Do not surface driver diagnostics. The adapter must also cancel all I/O on abort.
  }
}

async function untilAborted<T>(
  signal: AbortSignal,
  task: () => Promise<T>,
  discard?: (result: T) => void,
): Promise<T | undefined> {
  if (signal.aborted) {
    return;
  }
  const { promise, resolve } = Promise.withResolvers<undefined>();
  const wake = () => resolve(undefined);
  signal.addEventListener("abort", wake, { once: true });
  try {
    return await Promise.race([
      promise,
      task().then((result) => {
        if (!signal.aborted) {
          return result;
        }
        discard?.(result);
        return undefined;
      }),
    ]);
  } finally {
    signal.removeEventListener("abort", wake);
  }
}

export class DatabaseWorkflow {
  readonly #client: DatabaseClientPort | undefined;
  readonly #secrets: DatabaseSecretSource | undefined;

  constructor(client?: DatabaseClientPort, secrets?: DatabaseSecretSource) {
    this.#client = client;
    this.#secrets = secrets;
  }

  async run(action: DatabaseAction): Promise<Receipt> {
    const { profile, lease, operation, kind } = action;
    const { request, signal } = lease;
    const client = this.#client;
    const secrets = this.#secrets;
    let journalFailed = false;
    const persist = <T>(write: () => T): T => {
      try {
        return write();
      } catch {
        journalFailed = true;
        throw new Error("database journal unavailable");
      }
    };
    const refuse = (code: Refusal) => persist(() => operation.finish({ state: "refused", code }));
    const unknown = () => persist(() => operation.finish({ state: "unknown" }));
    const validationFailed = () =>
      persist(() => operation.finish({ state: "rotation_validation_failed" }));
    if (!(client && secrets)) {
      return refuse("database_unavailable");
    }
    const recovery = kind === "rotate_database" ? action.recovery : undefined;
    const target = databaseTarget(kind, profile, recovery);
    const key =
      kind === "rotate_database"
        ? databaseMutationKey(profile.endpoint.serverId, profile.target.user, profile.target.host)
        : undefined;
    if (
      lease.intent !== "execute" ||
      !target ||
      target.digest !== lease.targetDigest ||
      target.digest !== operation.targetDigest ||
      key !== operation.mutationKey ||
      kind !== request.action ||
      request.provider !== target.provider ||
      operation.request.operationId !== request.operationId ||
      operation.request.action !== request.action ||
      operation.request.provider !== request.provider ||
      operation.request.selectionId !== request.selectionId ||
      operation.request.version !== request.version
    ) {
      return refuse("scope_changed");
    }
    const failure = () =>
      lease.failure() ??
      (databaseTarget(kind, profile, recovery)?.digest === target.digest
        ? undefined
        : "scope_changed");
    let invalid = failure();
    if (invalid) {
      return refuse(invalid);
    }
    let inspected: string | undefined;
    if (kind === "rotate_database") {
      if (action.journal.enrollmentId !== lease.enrollment.enrollmentId) {
        return refuse("scope_changed");
      }
      const inspection = databaseTarget("inspect_database", profile);
      if (!inspection) {
        return refuse("invalid_selection");
      }
      inspected = persist(() =>
        action.journal.confirmedInspection(
          action.recovery.inspectOperationId,
          inspection.digest,
          lease.caller,
        ),
      );
      if (!inspected) {
        return refuse("database_preflight_failed");
      }
      if (
        !persist(() =>
          action.journal.confirmedRecovery(
            action.recovery.saveOperationId,
            action.recovery.snapshot,
            recoveryDatabaseKey(profile),
            lease.caller,
          ),
        )
      ) {
        return refuse("recovery_not_confirmed");
      }
    }

    let route: CredentialFreeDatabaseConnection | undefined;
    let dba: DatabaseAdminSession | undefined;
    let verifyRoute: CredentialFreeDatabaseConnection | undefined;
    let login: DatabaseLogin | undefined;
    let dbaSecret: SecretHandle | undefined;
    let staged: PrivateStagedSecret | undefined;
    let inUse: Uint8Array | undefined;
    const trackSecret =
      <T>(consume: (bytes: Uint8Array) => Promise<T>) =>
      async (bytes: Uint8Array): Promise<T> => {
        inUse = bytes;
        try {
          return await consume(bytes);
        } finally {
          inUse = undefined;
        }
      };
    const abort = () => {
      inUse?.fill(0);
      staged?.handle.discard();
      dbaSecret?.discard();
      closeConnection(login);
      closeConnection(verifyRoute);
      closeConnection(dba);
      closeConnection(route);
      login = undefined;
      verifyRoute = undefined;
      dba = undefined;
      route = undefined;
    };
    signal.addEventListener("abort", abort, { once: true });
    let dispatched = false;
    let confirmed = false;
    try {
      route = await untilAborted(
        signal,
        () => client.connectWithoutCredentials(profile.endpoint, signal),
        closeConnection,
      );
      invalid = failure();
      if (invalid) {
        return refuse(invalid);
      }
      if (!(route && routeMatches(route, profile.endpoint, lease))) {
        return refuse("unsafe_database_route");
      }
      const approvedRoute = route;
      dbaSecret = await untilAborted(
        signal,
        () => secrets.resolveDba(profile.dbaCredential, lease),
        (handle) => handle?.discard(),
      );
      invalid = failure();
      if (invalid) {
        return refuse(invalid);
      }
      if (!dbaSecret) {
        return refuse("database_unavailable");
      }
      if (!routeMatches(approvedRoute, profile.endpoint, lease)) {
        return refuse("unsafe_database_route");
      }
      dba = await dbaSecret.use(
        lease,
        "authenticate_dba",
        trackSecret((bytes) =>
          untilAborted(
            signal,
            () => approvedRoute.authenticateDba(profile.dba, bytes, signal),
            closeConnection,
          ),
        ),
      );
      invalid = failure();
      if (invalid) {
        return refuse(invalid);
      }
      if (!dba) {
        return refuse("database_preflight_failed");
      }
      const session = dba;
      if (
        !samePrincipal(await untilAborted(signal, () => session.currentUser(signal)), profile.dba)
      ) {
        return refuse(failure() ?? "incorrect_database_actor");
      }
      invalid = failure();
      if (invalid) {
        return refuse(invalid);
      }
      const inspectFingerprint = async () =>
        databaseAccountFingerprint(
          await untilAborted(signal, () => session.inspectAccount(profile.target, signal)),
          profile.target,
          profile.applicationSchemas,
        );
      const baseline = await inspectFingerprint();
      invalid = failure();
      if (invalid) {
        return refuse(invalid);
      }
      if (!baseline) {
        return refuse("database_preflight_failed");
      }
      if (kind === "inspect_database") {
        return persist(() => operation.confirmInspection(baseline));
      }
      if (baseline !== inspected) {
        return refuse("database_preflight_failed");
      }

      verifyRoute = await untilAborted(
        signal,
        () => client.connectWithoutCredentials(profile.endpoint, signal),
        closeConnection,
      );
      invalid = failure();
      if (invalid) {
        return refuse(invalid);
      }
      if (!(verifyRoute && routeMatches(verifyRoute, profile.endpoint, lease))) {
        return refuse("unsafe_database_route");
      }
      const approvedVerifyRoute = verifyRoute;
      staged = await untilAborted(
        signal,
        () => secrets.resolveStaged(action.recovery, lease),
        (secret) => secret?.handle.discard(),
      );
      invalid = failure();
      if (invalid) {
        return refuse(invalid);
      }
      if (
        !staged ||
        staged.privacy !== "confirmed_private_recovery_vault" ||
        !sameSnapshot(staged.snapshot, action.recovery.snapshot) ||
        staged.fieldId !== action.recovery.fieldId ||
        !samePrincipal(staged.account, profile.target) ||
        staged.endpoint.dnsName !== profile.endpoint.dnsName ||
        staged.endpoint.port !== profile.endpoint.port
      ) {
        return refuse("recovery_not_confirmed");
      }
      const handoff = await untilAborted(signal, () =>
        secrets.handoffReady(action.recovery, lease),
      );
      invalid = failure();
      if (invalid) {
        return refuse(invalid);
      }
      if (handoff !== "confirmed_ready") {
        return refuse("transport_unavailable");
      }
      if (
        !samePrincipal(await untilAborted(signal, () => session.currentUser(signal)), profile.dba)
      ) {
        return refuse(failure() ?? "incorrect_database_actor");
      }
      invalid = failure();
      if (invalid) {
        return refuse(invalid);
      }
      const latest = await inspectFingerprint();
      invalid = failure();
      if (invalid) {
        return refuse(invalid);
      }
      if (latest !== baseline) {
        return refuse("database_preflight_failed");
      }

      const mutationRoutesMatch = () =>
        route === approvedRoute &&
        dba === session &&
        verifyRoute === approvedVerifyRoute &&
        routeMatches(approvedRoute, profile.endpoint, lease) &&
        routeMatches(approvedVerifyRoute, profile.endpoint, lease);
      const result = await staged.handle.consumeRecovery(
        lease,
        action.recovery.snapshot,
        action.recovery.fieldId,
        trackSecret(async (bytes) => {
          const revoked = failure();
          if (revoked) {
            return refuse(revoked);
          }
          if (!mutationRoutesMatch()) {
            return refuse("unsafe_database_route");
          }
          const blocked = persist(() => operation.dispatch(action.recovery.snapshot));
          if (blocked) {
            return refuse(blocked);
          }
          dispatched = true;
          if (failure() || !mutationRoutesMatch()) {
            return unknown();
          }
          const changed = await untilAborted(signal, () =>
            session.changePassword(profile.target, bytes, baseline, signal),
          );
          if (changed !== "confirmed") {
            return unknown();
          }
          confirmed = true;
          if (
            failure() ||
            (await inspectFingerprint()) !== baseline ||
            failure() ||
            !routeMatches(approvedVerifyRoute, profile.endpoint, lease)
          ) {
            return validationFailed();
          }
          login = await untilAborted(
            signal,
            () => approvedVerifyRoute.authenticateTarget(profile.target, bytes, signal),
            closeConnection,
          );
          const verified = login;
          if (
            failure() ||
            !verified ||
            !samePrincipal(
              await untilAborted(signal, () => verified.currentUser(signal)),
              profile.target,
            ) ||
            failure() ||
            (await untilAborted(signal, () => verified.selectOne(signal))) !== 1 ||
            failure()
          ) {
            return validationFailed();
          }
          if ((await inspectFingerprint()) !== baseline || failure() || !mutationRoutesMatch()) {
            return validationFailed();
          }
          return persist(() =>
            operation.confirmRotation(action.recovery.snapshot, action.recovery.handoffPlanDigest),
          );
        }),
      );
      return result ?? refuse(failure() ?? "recovery_not_confirmed");
    } catch {
      if (journalFailed) {
        throw new Error("database journal unavailable");
      }
      if (confirmed) {
        return validationFailed();
      }
      if (dispatched) {
        return unknown();
      }
      return refuse(failure() ?? "database_preflight_failed");
    } finally {
      signal.removeEventListener("abort", abort);
      abort();
    }
  }
}
