// The control plane carries correlation, not authority. All provider, database,
// recipient and secret selections are resolved by the native worker.
export const ACTION_VERSION = 1;
export const APPROVAL_MAX_MS = 120_000;
export const EXECUTION_MAX_MS = 60_000;
export const SHARE_TTL_SECONDS = 3600;

export type ActionKind = "inspect_database" | "save_new" | "rotate_database" | "share_recipient";
export type Provider = "1password" | "bitwarden";

declare const opaque: unique symbol;
type Opaque<Kind extends string> = string & { readonly [opaque]: Kind };
export type OperationId = Opaque<"operation">;
export type SelectionId = Opaque<"selection">;

function correlation<T extends OperationId | SelectionId>(value: unknown): T | undefined {
  // Neither provider's native item ID, a link nor a vault ref fits this format.
  return typeof value === "string" && value.length === 32 && /^[0-9a-f]{32}$/u.test(value)
    ? (value as T)
    : undefined;
}

export function operationId(value: unknown): OperationId | undefined {
  return correlation<OperationId>(value);
}

export function selectionId(value: unknown): SelectionId | undefined {
  return correlation<SelectionId>(value);
}

export interface ActionRequest {
  readonly version: typeof ACTION_VERSION;
  readonly operationId: OperationId;
  readonly selectionId: SelectionId;
  readonly provider: Provider;
  readonly action: ActionKind;
}

export type Refusal =
  | "unauthorized"
  | "wrong_node"
  | "incompatible_version"
  | "not_configured"
  | "invalid_selection"
  | "manual_only"
  | "approval_denied"
  | "approval_expired"
  | "scope_revoked"
  | "scope_changed"
  | "operation_conflict"
  | "reconciliation_required"
  | "blacklisted"
  | "item_exists"
  | "provider_unavailable"
  | "provider_policy"
  | "unsupported_item"
  | "stale_snapshot"
  | "recipient_mismatch"
  | "transport_unavailable"
  | "database_unavailable"
  | "unsafe_database_route"
  | "incorrect_database_actor"
  | "database_preflight_failed"
  | "recovery_not_confirmed"
  | "storage_unavailable";

export type Outcome =
  | { readonly state: "refused"; readonly code: Refusal }
  | { readonly state: "running" }
  | { readonly state: "inspected" }
  | { readonly state: "saved"; readonly evidence: "provider_receipt" | "reconciled" }
  | { readonly state: "rotated_and_verified" }
  | { readonly state: "rotation_validation_failed" }
  | { readonly state: "unknown"; readonly stage: "save" | "rotate" | "create_share" }
  | {
      readonly state: "share_created";
      readonly ttlSeconds: typeof SHARE_TTL_SECONDS;
      readonly transport: "not_attempted" | "unknown" | "accepted" | "delivered";
      readonly recipient: "unobservable" | "opened";
    };

export interface Receipt {
  readonly version: typeof ACTION_VERSION;
  readonly operationId: OperationId;
  readonly provider: Provider;
  readonly action: ActionKind;
  readonly outcome: Outcome;
}

function isActionKind(value: unknown): value is ActionKind {
  return (
    value === "inspect_database" ||
    value === "save_new" ||
    value === "rotate_database" ||
    value === "share_recipient"
  );
}

export function parseActionRequest(value: unknown): ActionRequest | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    return;
  }
  if (
    Object.keys(value).length !== 5 ||
    !["version", "operationId", "selectionId", "provider", "action"].every((key) =>
      Object.hasOwn(value, key),
    )
  ) {
    return;
  }
  const {
    version,
    operationId: operation,
    selectionId: selection,
    provider,
    action,
  } = value as Record<string, unknown>;
  const id = operationId(operation);
  const selector = selectionId(selection);
  if (version !== ACTION_VERSION || !id || !selector || !isActionKind(action)) {
    return;
  }
  if (provider !== "1password" && provider !== "bitwarden") {
    return;
  }
  return Object.freeze({ version, operationId: id, selectionId: selector, provider, action });
}

// Pick fields explicitly at the output boundary. A typed SDK result with extra
// enumerable diagnostic fields must never become a response body by spreading it.
function safeOutcome(outcome: Outcome): Outcome {
  switch (outcome.state) {
    case "refused":
      return { state: outcome.state, code: outcome.code };
    case "saved":
      return { state: outcome.state, evidence: outcome.evidence };
    case "unknown":
      return { state: outcome.state, stage: outcome.stage };
    case "share_created":
      return {
        state: outcome.state,
        ttlSeconds: SHARE_TTL_SECONDS,
        transport: outcome.transport,
        recipient: outcome.recipient,
      };
    case "inspected":
    case "running":
    case "rotated_and_verified":
    case "rotation_validation_failed":
      return { state: outcome.state };
  }
}

export function receipt(request: ActionRequest, outcome: Outcome): Receipt {
  return {
    version: ACTION_VERSION,
    operationId: request.operationId,
    provider: request.provider,
    action: request.action,
    outcome: safeOutcome(outcome),
  };
}
