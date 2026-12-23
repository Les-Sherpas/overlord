import { createHash, randomBytes } from "node:crypto";
import type { ActionKind, ActionRequest, Provider, Refusal } from "./contract.ts";
import { APPROVAL_MAX_MS, EXECUTION_MAX_MS, parseActionRequest } from "./contract.ts";
import type { LocalAuthorization } from "./local.ts";

export interface NativeEnrollment {
  readonly enrollmentId: string;
  readonly nodeId: string;
  readonly nodeKeyFingerprint: string;
  readonly helperKeyFingerprint: string;
  readonly headscaleDeviceId: string;
  readonly owner: string;
}

export interface NativeCaller {
  readonly owner: string;
  readonly role: "owner" | "main";
  readonly workspace: string;
  readonly session: string;
  readonly ticket: string;
}

type TargetField = readonly [label: string, value: string | number];

export interface NativeTarget {
  readonly action: ActionKind;
  readonly provider: Provider;
  readonly digest: string;
  readonly fields: readonly TargetField[];
}

// Fields come from local policy and contain only authoritative scope metadata.
// This object is for the native confirmation UI, never the control plane.
export function nativeTarget(
  action: ActionKind,
  provider: Provider,
  fields: readonly TargetField[],
): NativeTarget {
  const invisible = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u;
  if (fields.length === 0 || fields.length > 32) {
    throw new TypeError("invalid local approval metadata");
  }
  const sorted = fields.map(([label, value]): TargetField => Object.freeze([label, value]));
  sorted.sort(([a], [b]) => (a < b ? -1 : a === b ? 0 : 1));
  for (const [index, [label, value]] of sorted.entries()) {
    if (
      !label.trim() ||
      label.length > 80 ||
      invisible.test(label) ||
      sorted[index - 1]?.[0] === label ||
      (typeof value === "string"
        ? !value.trim() || value.length > 512 || invisible.test(value)
        : !Number.isSafeInteger(value))
    ) {
      throw new TypeError("invalid local approval metadata");
    }
  }
  return Object.freeze({
    action,
    provider,
    digest: hash([action, provider, sorted]),
    fields: Object.freeze(sorted),
  });
}

function hash(metadata: readonly unknown[]): string {
  return createHash("sha256").update(JSON.stringify(metadata)).digest("hex");
}

export interface ApprovalChallenge {
  readonly digest: string;
  readonly nonce: string;
}

export interface VerifiedNativeStatusScope {
  readonly enrollment: NativeEnrollment;
  readonly caller: NativeCaller;
  readonly connectionId: string;
  readonly policyRevision: string;
  readonly runtimeEpoch: string;
  readonly provider: Provider;
  readonly action: ActionKind;
  readonly operationId: ActionRequest["operationId"];
  readonly selectionId: ActionRequest["selectionId"];
  /** Local monotonic deadline; continuation requires a current short owner/central lease. */
  readonly leaseUntil: number;
}

export type ApprovalIntent = "execute" | "reconcile_save";

export interface VerifiedNativeScope extends VerifiedNativeStatusScope {
  readonly targetDigest: string;
  readonly intent: ApprovalIntent;
}

// This is an adapter trust boundary, not a way to turn an advertised capability
// or a legacy vault-unlock into proof. A platform implementation must verify the
// paired device key on the authenticated uplink, current node/role/provider/action
// entitlements, the local allowlist + known-good blacklist, and non-bypassable
// native IPC/execution isolation. A change subscription must invalidate on sleep,
// policy reload, provider lock/session stop and uplink/node/role revocation.
export interface NativeTrustBoundary {
  currentScope(request: ActionRequest, intent: ApprovalIntent): VerifiedNativeScope | undefined;
  /** Verify explicit receipt authorization without resolving the action's local target or revision. */
  currentStatusScope(request: ActionRequest): VerifiedNativeStatusScope | undefined;
  /** Authenticate the owner grant for the exact digest/uplink and redeem its token once. */
  takeOwnerGrant(
    challenge: ApprovalChallenge,
    signal: AbortSignal,
  ): Promise<ApprovalChallenge | undefined>;
  /** Native device-owner biometrics only (no password), confirming the displayed exact target. */
  confirmBiometricOnly(
    challenge: ApprovalChallenge,
    target: NativeTarget,
    signal: AbortSignal,
    intent: ApprovalIntent,
  ): Promise<"confirmed" | "denied" | "unavailable">;
  onChange(recheck: () => void): () => void;
}

const nativeLeaseMarker: unique symbol = Symbol("native vault action lease");
export const MAX_NATIVE_LEASE_MS = 15_000;

export interface NativeLease extends LocalAuthorization {
  readonly [nativeLeaseMarker]: true;
  readonly caller: NativeCaller;
  readonly enrollment: NativeEnrollment;
  readonly targetDigest: string;
  readonly intent: ApprovalIntent;
  readonly signal: AbortSignal;
  failure(): Refusal | undefined;
  close(): void;
}

export interface PendingNativeApproval {
  readonly challenge: ApprovalChallenge;
  readonly signal: AbortSignal;
  failure(): Refusal | undefined;
  approve(): Promise<NativeLease | Refusal>;
  close(): void;
}

function enrollmentFields(enrollment: NativeEnrollment): readonly string[] {
  return [
    enrollment.enrollmentId,
    enrollment.nodeId,
    enrollment.nodeKeyFingerprint,
    enrollment.helperKeyFingerprint,
    enrollment.headscaleDeviceId,
    enrollment.owner,
  ];
}

function callerFields(caller: NativeCaller): readonly string[] {
  return [caller.owner, caller.role, caller.workspace, caller.session, caller.ticket];
}

export async function untilAborted<T>(
  signal: AbortSignal,
  work: () => Promise<T>,
): Promise<T | undefined> {
  if (signal.aborted) {
    return;
  }
  const { promise, resolve } = Promise.withResolvers<undefined>();
  const wake = () => resolve(undefined);
  signal.addEventListener("abort", wake, { once: true });
  try {
    return await Promise.race([promise, work()]);
  } finally {
    signal.removeEventListener("abort", wake);
  }
}

export class NativeApprovals {
  readonly #enrollmentId: string;
  readonly #pinned: string;
  readonly #owner: string;
  readonly #boundary: NativeTrustBoundary | undefined;
  readonly #now: () => number;

  constructor(
    pinned: NativeEnrollment,
    boundary?: NativeTrustBoundary,
    now: () => number = performance.now.bind(performance),
  ) {
    const fields = enrollmentFields(pinned);
    if (fields.some((value) => !value)) {
      throw new TypeError("missing native enrollment identity");
    }
    this.#enrollmentId = pinned.enrollmentId;
    this.#pinned = hash(fields);
    this.#owner = pinned.owner;
    this.#boundary = boundary;
    this.#now = now;
  }

  get enrollmentId(): string {
    return this.#enrollmentId;
  }

  #callerIdentity(caller: NativeCaller): string | undefined {
    const identity = callerFields(caller);
    if (
      caller.owner !== this.#owner ||
      (caller.role !== "owner" && caller.role !== "main") ||
      identity.some((value) => !value)
    ) {
      return;
    }
    return hash(identity);
  }

  #verifyScope(
    request: ActionRequest,
    callerDigest: string,
    scope: VerifiedNativeStatusScope | undefined,
  ): Refusal | undefined {
    if (!scope) {
      return "scope_revoked";
    }
    if (hash(enrollmentFields(scope.enrollment)) !== this.#pinned) {
      return "wrong_node";
    }
    if (
      hash(callerFields(scope.caller)) !== callerDigest ||
      scope.provider !== request.provider ||
      scope.action !== request.action ||
      scope.operationId !== request.operationId ||
      scope.selectionId !== request.selectionId
    ) {
      return "scope_changed";
    }
    const now = this.#now();
    if (
      !(
        scope.connectionId &&
        scope.policyRevision &&
        scope.runtimeEpoch &&
        Number.isFinite(scope.leaseUntil)
      ) ||
      scope.leaseUntil <= now ||
      scope.leaseUntil - now > MAX_NATIVE_LEASE_MS
    ) {
      return "scope_revoked";
    }
    return undefined;
  }

  statusRefusal(input: ActionRequest, caller: NativeCaller): Refusal | undefined {
    const boundary = this.#boundary;
    if (!boundary) {
      return "not_configured";
    }
    const request = parseActionRequest(input);
    if (!request) {
      return "invalid_selection";
    }
    const actor = this.#callerIdentity(caller);
    if (!actor) {
      return "unauthorized";
    }
    try {
      return this.#verifyScope(request, actor, boundary.currentStatusScope(request));
    } catch {
      return "scope_revoked";
    }
  }

  begin(
    input: ActionRequest,
    selection: NativeTarget,
    caller: NativeCaller,
    intent: ApprovalIntent = "execute",
  ): PendingNativeApproval | Refusal {
    const boundary = this.#boundary;
    if (!boundary) {
      return "not_configured";
    }
    const request = parseActionRequest(input);
    if (!request) {
      return "invalid_selection";
    }
    if (intent !== "execute" && (intent !== "reconcile_save" || request.action !== "save_new")) {
      return "invalid_selection";
    }
    const target = nativeTarget(selection.action, selection.provider, selection.fields);
    if (
      target.digest !== selection.digest ||
      target.action !== request.action ||
      target.provider !== request.provider
    ) {
      return "invalid_selection";
    }
    const callerDigest = this.#callerIdentity(caller);
    if (!callerDigest) {
      return "unauthorized";
    }
    const actor: NativeCaller = Object.freeze({
      owner: caller.owner,
      role: caller.role,
      workspace: caller.workspace,
      session: caller.session,
      ticket: caller.ticket,
    });
    const readScope = ():
      | { readonly binding: string; readonly scope: VerifiedNativeScope }
      | Refusal => {
      try {
        const scope = boundary.currentScope(request, intent);
        if (!scope) {
          return "scope_revoked";
        }
        const failed = this.#verifyScope(request, callerDigest, scope);
        if (failed) {
          return failed;
        }
        if (scope.targetDigest !== target.digest || scope.intent !== intent) {
          return "scope_changed";
        }
        return {
          binding: hash([
            this.#pinned,
            callerDigest,
            scope.connectionId,
            scope.policyRevision,
            scope.runtimeEpoch,
          ]),
          scope,
        };
      } catch {
        return "scope_revoked";
      }
    };

    const initial = readScope();
    if (typeof initial === "string") {
      return initial;
    }
    const enrollment: NativeEnrollment = Object.freeze({ ...initial.scope.enrollment });
    const nonce = randomBytes(32).toString("hex");
    const challenge = Object.freeze({
      nonce,
      digest: hash([
        "vault-action-approval",
        request.version,
        request.operationId,
        request.selectionId,
        target.digest,
        initial.binding,
        intent,
        nonce,
      ]),
    });
    let deadline = this.#now() + APPROVAL_MAX_MS;
    let closed: Refusal | undefined;
    let redeemed = false;
    const aborted = new AbortController();
    let timer: NodeJS.Timeout | undefined;
    let unsubscribe: (() => void) | undefined;
    const clearWatch = () => {
      const dispose = unsubscribe;
      unsubscribe = undefined;
      try {
        dispose?.();
      } catch {
        // The authorization was already revoked; platform errors never leave this boundary.
      }
    };
    const stop = (code: Refusal) => {
      if (closed) {
        return;
      }
      closed = code;
      clearTimeout(timer);
      aborted.abort();
      clearWatch();
    };
    const check = (): Refusal | undefined => {
      if (closed) {
        return closed;
      }
      const remaining = deadline - this.#now();
      if (remaining <= 0) {
        stop("approval_expired");
        return closed;
      }
      const current = readScope();
      if (typeof current === "string" || current.binding !== initial.binding) {
        stop(typeof current === "string" ? current : "scope_changed");
        return closed;
      }
      clearTimeout(timer);
      timer = setTimeout(
        check,
        Math.ceil(Math.min(remaining, current.scope.leaseUntil - this.#now())),
      );
      timer.unref();
      return undefined;
    };
    try {
      unsubscribe = boundary.onChange(check);
    } catch {
      stop("scope_revoked");
    }
    if (closed) {
      clearWatch();
      return closed;
    }
    const failed = check();
    if (failed) {
      return failed;
    }

    const close = () => stop("scope_revoked");
    return Object.freeze({
      challenge,
      signal: aborted.signal,
      failure: check,
      close,
      approve: async (): Promise<NativeLease | Refusal> => {
        if (redeemed) {
          return "approval_denied";
        }
        redeemed = true;
        let reason = check();
        if (reason) {
          return reason;
        }
        try {
          const grant = await untilAborted(aborted.signal, () =>
            boundary.takeOwnerGrant(challenge, aborted.signal),
          );
          reason = check();
          if (reason) {
            return reason;
          }
          if (grant?.nonce !== nonce || grant.digest !== challenge.digest) {
            stop("approval_denied");
            return "approval_denied";
          }
          const biometric = await untilAborted(aborted.signal, () =>
            boundary.confirmBiometricOnly(challenge, target, aborted.signal, intent),
          );
          reason = check();
          if (reason) {
            return reason;
          }
          if (biometric !== "confirmed") {
            stop("approval_denied");
            return "approval_denied";
          }
        } catch {
          reason = check() ?? "approval_denied";
          stop(reason);
          return reason;
        }
        deadline = this.#now() + EXECUTION_MAX_MS;
        reason = check();
        if (reason) {
          return reason;
        }
        const lease: NativeLease = {
          [nativeLeaseMarker]: true,
          request,
          nodeId: enrollment.nodeId,
          workspace: actor.workspace,
          session: actor.session,
          caller: actor,
          enrollment,
          targetDigest: target.digest,
          intent,
          signal: aborted.signal,
          valid: () => check() === undefined,
          failure: check,
          close,
        };
        return Object.freeze(lease);
      },
    });
  }
}
