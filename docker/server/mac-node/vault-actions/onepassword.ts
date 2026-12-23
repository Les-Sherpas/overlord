import process from "node:process";
import { isDeepStrictEqual } from "node:util";
import {
  AllowedRecipientType,
  AllowedType,
  type Client,
  createClient,
  DesktopAuth,
  type Item,
  ItemCategory,
  type ItemCreateParams,
  type ItemField,
  ItemFieldType,
  type ItemOverview,
  type ItemShareAccountPolicy,
  ItemShareDuration,
  type ItemShareFiles,
  ItemState,
  type ValidRecipient,
} from "@1password/sdk";
import {
  type ActionRequest,
  type OperationId,
  type Outcome,
  type Refusal,
  SHARE_TTL_SECONDS,
} from "./contract.ts";
import {
  ItemRef,
  type ItemSnapshot,
  type LocalAuthorization,
  type OnePasswordVault,
  SecretHandle,
} from "./local.ts";

type Items = Client["items"];
export type OnePasswordSdk = {
  readonly items: Pick<Items, "get" | "list" | "create"> & {
    readonly shares: Pick<Items["shares"], "getAccountPolicy" | "validateRecipients" | "create">;
  };
};

export interface OnePasswordProfile {
  readonly vault: OnePasswordVault;
  // Trusted local provisioning, never inferred from provider tags or a request.
  readonly purpose: "ordinary" | "private_recovery";
  // Read authoritative current local policy. Missing/unreadable policy is not permission.
  readonly checkBlacklist: (
    vault: OnePasswordVault,
    itemId?: string,
  ) => Promise<"clear" | "blocked" | undefined>;
}

export type OnePasswordCheckpoint = (
  stage: "save" | "create_share" | "share_created" | "deliver",
) => Promise<boolean>;

export interface OnePasswordSaveDraft {
  readonly title: string;
  readonly username: string;
}

type LocalResult<T> =
  | { readonly ok: true; readonly value: T }
  | { readonly ok: false; readonly code: Refusal };
type SaveResult =
  | { readonly outcome: Extract<Outcome, { state: "saved" }>; readonly snapshot: ItemSnapshot }
  | { readonly outcome: Extract<Outcome, { state: "refused" | "unknown" }> };

export interface OnePasswordDeliveryEvidence {
  readonly kind: "accepted" | "delivered";
  readonly mailbox: string;
}

export interface OnePasswordPrivateRoute {
  readonly id: string;
  readonly mailbox: string;
  // Independently verified route: a single mailbox, no forwarding/copies, previews,
  // rewrites, body logging or telemetry. A syntactically valid address is not proof.
  readonly verifiedPrivateMailbox: true;
  // Synchronously verifies that this exact local route permit is still live.
  valid(): boolean;
  // The result, if any, must be correlated to this exact invocation, not a
  // generic status or a preview. The adapter receives only the in-memory URL.
  send(link: string, signal: AbortSignal): Promise<OnePasswordDeliveryEvidence | undefined>;
}

export interface OnePasswordShareCapability {
  // Neither GetAccountPolicy nor vault accessors prove effective user permissions.
  // This separate trusted check must establish current entitlement, view/copy and
  // share permissions, complete snapshot visibility, and enforcement at creation.
  // Its non-secret revision changes when any of that evidence changes.
  checkEligibility(snapshot: ItemSnapshot): Promise<{ readonly revision: string } | undefined>;
  privateRoute(mailbox: string): Promise<OnePasswordPrivateRoute | undefined>;
}

export interface OnePasswordShareSelection {
  readonly snapshot: ItemSnapshot;
  readonly mailbox: string;
  readonly ttlSeconds: typeof SHARE_TTL_SECONDS;
  readonly viewLimit: 1;
  // Set only by the native plan after verifying rotation for this snapshot.
  readonly privateRecovery?: true;
}

class ShareApproval implements OnePasswordShareSelection {
  readonly ttlSeconds: typeof SHARE_TTL_SECONDS = SHARE_TTL_SECONDS;
  readonly viewLimit = 1;
  readonly snapshot: ItemSnapshot;
  readonly mailbox: string;
  readonly routeId: string;
  readonly privateRecovery?: true;

  constructor(snapshot: ItemSnapshot, mailbox: string, routeId: string, privateRecovery?: true) {
    this.snapshot = snapshot;
    this.mailbox = mailbox;
    this.routeId = routeId;
    if (privateRecovery === true) {
      this.privateRecovery = true;
    }
    Object.freeze(this);
  }

  toJSON(): never {
    throw new TypeError("share approval is local-only");
  }
}
export type OnePasswordShareApproval = ShareApproval;

type PreparedShare = {
  readonly policy: ItemShareAccountPolicy;
  readonly policyStamp: string;
  readonly eligibilityRevision: string;
  readonly recipient: Extract<ValidRecipient, { type: "Email" }>;
  readonly route: OnePasswordPrivateRoute;
};

type ApprovalBinding = {
  readonly request: ActionRequest;
  readonly policyStamp: string;
  readonly eligibilityRevision: string;
};

const success = <T>(value: T): LocalResult<T> => ({ ok: true, value });
const failure = (code: Refusal) => ({ ok: false as const, code });
const refused = (code: Refusal) => ({ state: "refused" as const, code });
const unknownSave = { state: "unknown", stage: "save" } as const;
const unknownShare = { state: "unknown", stage: "create_share" } as const;
const itemIdPattern = /^[a-z0-9]{26}$/u;
const operationTagPrefix = "overlord-vault-op-";
const privateRecoveryTag = "overlord-private-recovery";
const passwordFieldId = "password";
const operationTag = (id: OperationId) => `${operationTagPrefix}${id}`;
const titleKey = (title: string) => title.trim().toLowerCase();
const utf8 = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
const utf8Encoder = new TextEncoder();

function plain(text: string, limit: number): boolean {
  return (
    typeof text === "string" &&
    text.length <= limit &&
    text.trim().length > 0 &&
    !/\p{Cc}/u.test(text)
  );
}

function validDraft(draft: OnePasswordSaveDraft): boolean {
  return (
    plain(draft.title, 200) && draft.title === draft.title.trim() && plain(draft.username, 200)
  );
}

function matchesSaveTags(tags: readonly string[], tag: string, privateRecovery: boolean): boolean {
  return (
    tags.length === (privateRecovery ? 2 : 1) &&
    tags.includes(tag) &&
    (!privateRecovery || tags.includes(privateRecoveryTag))
  );
}

function validMailbox(mailbox: string): boolean {
  // Literal addr-spec, not a display name, quoted list, alias expansion or domain.
  return (
    mailbox === mailbox.trim() &&
    mailbox.length <= 254 &&
    /^[a-zA-Z0-9_%'-]+(?:\.[a-zA-Z0-9_%'-]+)*@[a-zA-Z0-9](?:[a-zA-Z0-9-]*[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]*[a-zA-Z0-9])?)+$/u.test(
      mailbox,
    )
  );
}

function routeRefusal(
  route: OnePasswordPrivateRoute,
  mailbox: string,
  expectedId?: string,
): Refusal | undefined {
  try {
    if (
      route.verifiedPrivateMailbox !== true ||
      !plain(route.id, 200) ||
      (expectedId !== undefined && route.id !== expectedId) ||
      typeof route.send !== "function"
    ) {
      return "transport_unavailable";
    }
    if (route.mailbox !== mailbox) {
      return "recipient_mismatch";
    }
    return route.valid() === true ? undefined : "transport_unavailable";
  } catch {
    return "transport_unavailable";
  }
}

function validProviderLink(link: string): boolean {
  // Published share service URL format. Do not fetch it (even as a preview).
  return (
    typeof link === "string" &&
    /^https:\/\/share\.1password\.com\/s#[A-Za-z0-9+/_-]{43}=?(?![\s\S])/u.test(link)
  );
}

function allowedWebsite(url: string): boolean {
  if (!URL.canParse(url)) {
    return false;
  }
  const website = new URL(url);
  return (
    website.protocol === "https:" &&
    !website.username &&
    !website.password &&
    !website.search &&
    !website.hash
  );
}

function exactField(field: ItemField, name: string, kind: ItemField["fieldType"]): boolean {
  return (
    field.id === name &&
    field.fieldType === kind &&
    field.sectionId === undefined &&
    field.details === undefined &&
    typeof field.value === "string" &&
    field.value.length > 0
  );
}

function simpleCredential(item: Item): { username?: string; password: string } | undefined {
  if (
    !plain(item.title, 200) ||
    item.document !== undefined ||
    item.files.length !== 0 ||
    item.sections.length !== 0 ||
    item.notes !== "" ||
    item.websites.length > 1 ||
    item.websites.some(({ url }) => !allowedWebsite(url))
  ) {
    return;
  }
  let username: string | undefined;
  let password: string | undefined;
  for (const field of item.fields) {
    if (username === undefined && exactField(field, "username", ItemFieldType.Text)) {
      username = field.value;
    } else if (
      password === undefined &&
      exactField(field, passwordFieldId, ItemFieldType.Concealed)
    ) {
      password = field.value;
    } else {
      return;
    }
  }
  if (!password || /^otpauth:/iu.test(password)) {
    return;
  }
  if (item.category === ItemCategory.Login && username !== undefined) {
    return { username, password };
  }
  if (item.category === ItemCategory.Password && username === undefined) {
    return { password };
  }
  return undefined;
}

const durations = Object.values(ItemShareDuration);
const shareTypes = Object.values(AllowedType);
const recipientTypes = Object.values(AllowedRecipientType);
const validViews = (views: number | null | undefined) =>
  views == null || (Number.isSafeInteger(views) && views > 0);
const validTypes = <T>(values: T[], known: readonly T[]) =>
  Array.isArray(values) && values.every((value) => known.includes(value));

function filePolicyStamp(files: ItemShareFiles): unknown[] | undefined {
  if (
    !files ||
    typeof files.allowed !== "boolean" ||
    !Number.isSafeInteger(files.maxSize) ||
    files.maxSize < 0 ||
    (files.allowedTypes !== undefined && !validTypes(files.allowedTypes, shareTypes)) ||
    (files.allowedRecipientTypes !== undefined &&
      !validTypes(files.allowedRecipientTypes, recipientTypes)) ||
    (files.maxExpiry !== undefined && !durations.includes(files.maxExpiry)) ||
    (files.defaultExpiry !== undefined && !durations.includes(files.defaultExpiry)) ||
    !validViews(files.maxViews)
  ) {
    return;
  }
  return [
    files.allowed,
    files.maxSize,
    files.allowedTypes?.slice().sort(),
    files.allowedRecipientTypes?.slice().sort(),
    files.maxExpiry,
    files.defaultExpiry,
    files.maxViews,
  ];
}

function policyStamp(policy: ItemShareAccountPolicy): string | undefined {
  const files = filePolicyStamp(policy.files);
  if (
    !(files && durations.includes(policy.maxExpiry) && durations.includes(policy.defaultExpiry)) ||
    durations.indexOf(policy.defaultExpiry) > durations.indexOf(policy.maxExpiry) ||
    !validViews(policy.maxViews) ||
    !validTypes(policy.allowedTypes, shareTypes) ||
    !policy.allowedTypes.includes(AllowedType.Authenticated) ||
    !validTypes(policy.allowedRecipientTypes, recipientTypes) ||
    !policy.allowedRecipientTypes.includes(AllowedRecipientType.Email)
  ) {
    return;
  }
  return JSON.stringify([
    policy.maxExpiry,
    policy.defaultExpiry,
    policy.maxViews,
    policy.allowedTypes.slice().sort(),
    policy.allowedRecipientTypes.slice().sort(),
    files,
  ]);
}

function live(authorization: LocalAuthorization): boolean {
  return !authorization.signal.aborted && authorization.valid();
}

function authorized(authorization: LocalAuthorization, action: ActionRequest["action"]): boolean {
  return (
    authorization.request.provider === "1password" &&
    authorization.request.action === action &&
    live(authorization)
  );
}

function shareCreated(
  transport: Extract<Outcome, { state: "share_created" }>["transport"],
): Outcome {
  return {
    state: "share_created",
    ttlSeconds: SHARE_TTL_SECONDS,
    transport,
    recipient: "unobservable",
  };
}

export class OnePasswordAdapter {
  readonly #vault: OnePasswordVault;
  readonly #purpose: OnePasswordProfile["purpose"];
  readonly #approvals = new WeakMap<ShareApproval, ApprovalBinding>();
  readonly #sdk: OnePasswordSdk;
  readonly #checkBlacklist: OnePasswordProfile["checkBlacklist"];
  readonly #shareCapability: OnePasswordShareCapability | undefined;

  constructor(
    sdk: OnePasswordSdk,
    profile: OnePasswordProfile,
    shareCapability?: OnePasswordShareCapability,
  ) {
    this.#sdk = sdk;
    this.#vault = Object.freeze({
      accountId: profile.vault.accountId,
      vaultId: profile.vault.vaultId,
    });
    this.#purpose = profile.purpose;
    this.#checkBlacklist = profile.checkBlacklist;
    this.#shareCapability = shareCapability;
  }

  get vault(): OnePasswordVault {
    return this.#vault;
  }

  #matchesPurpose(privateRecovery?: true): boolean {
    return this.#purpose === (privateRecovery === true ? "private_recovery" : "ordinary");
  }

  async #blacklist(itemId?: string): Promise<Refusal | undefined> {
    const result = await this.#checkBlacklist(this.#vault, itemId);
    if (result === "blocked") {
      return "blacklisted";
    }
    if (result !== "clear") {
      return "provider_policy";
    }
    return undefined;
  }

  #snapshot(item: Item): ItemSnapshot | undefined {
    if (
      item.vaultId !== this.#vault.vaultId ||
      !Number.isSafeInteger(item.version) ||
      item.version < 1
    ) {
      return;
    }
    const ref = ItemRef.onePassword(this.#vault, item.id);
    return ref ? Object.freeze({ ref, revision: item.version }) : undefined;
  }

  #scopedItemId(ref: ItemRef): string | undefined {
    const identity = ref.onePasswordIdentity();
    if (
      identity &&
      identity.vault.accountId === this.#vault.accountId &&
      identity.vault.vaultId === this.#vault.vaultId
    ) {
      return identity.itemId;
    }
    return undefined;
  }

  async #read(ref: ItemRef, authorization: LocalAuthorization, revision?: number) {
    const itemId = this.#scopedItemId(ref);
    if (!itemId) {
      return failure("invalid_selection");
    }
    const denied = await this.#blacklist(itemId);
    if (denied) {
      return failure(denied);
    }
    if (!live(authorization)) {
      return failure("scope_revoked");
    }
    const item = await this.#sdk.items.get(this.#vault.vaultId, itemId);
    const snapshot = this.#snapshot(item);
    if (!snapshot || item.id !== itemId || (revision !== undefined && item.version !== revision)) {
      return failure("stale_snapshot");
    }
    const credential = simpleCredential(item);
    if (!credential) {
      return failure("unsupported_item");
    }
    return success({ item, snapshot, credential });
  }

  async select(
    ref: ItemRef,
    authorization: LocalAuthorization,
  ): Promise<LocalResult<ItemSnapshot>> {
    try {
      if (!authorized(authorization, "share_recipient")) {
        return failure("scope_revoked");
      }
      if (!this.#matchesPurpose()) {
        return failure("recovery_not_confirmed");
      }
      const result = await this.#read(ref, authorization);
      if (!live(authorization)) {
        return failure("scope_revoked");
      }
      if (!result.ok) {
        return result;
      }
      return result.value.item.tags.includes(privateRecoveryTag)
        ? failure("recovery_not_confirmed")
        : success(result.value.snapshot);
    } catch {
      return failure("provider_unavailable");
    }
  }

  // Only for the confirmed saved snapshot already bound to the approved rotation
  // in the native journal. The reserved tag is not itself authority or a lookup key.
  async recoverySecret(
    snapshot: ItemSnapshot,
    authorization: LocalAuthorization,
  ): Promise<LocalResult<SecretHandle>> {
    try {
      if (!authorized(authorization, "rotate_database")) {
        return failure("scope_revoked");
      }
      if (!this.#matchesPurpose(true)) {
        return failure("recovery_not_confirmed");
      }
      if (!Number.isSafeInteger(snapshot.revision) || snapshot.revision < 1) {
        return failure("invalid_selection");
      }
      const got = await this.#read(snapshot.ref, authorization, snapshot.revision);
      if (!got.ok) {
        return got;
      }
      const { item, credential, snapshot: fetchedSnapshot } = got.value;
      const tag = item.tags.find((value) => value.startsWith(operationTagPrefix));
      if (
        item.category !== ItemCategory.Login ||
        item.websites.length !== 0 ||
        !tag ||
        !/^[0-9a-f]{32}$/u.test(tag.slice(operationTagPrefix.length)) ||
        !matchesSaveTags(item.tags, tag, true)
      ) {
        return failure("recovery_not_confirmed");
      }
      if (!live(authorization)) {
        return failure("scope_revoked");
      }
      const handle = SecretHandle.createRecovery(
        utf8Encoder.encode(credential.password),
        authorization,
        fetchedSnapshot,
        passwordFieldId,
      );
      return handle ? success(handle) : failure("recovery_not_confirmed");
    } catch {
      return failure("provider_unavailable");
    }
  }

  #list() {
    // Archived items can still conflict with a title or a reserved operation tag.
    return this.#sdk.items.list(this.#vault.vaultId, {
      type: "ByState",
      content: { active: true, archived: true },
    });
  }

  async saveNew({
    authorization,
    draft,
    secret,
    checkpoint,
    privateRecovery,
  }: {
    readonly authorization: LocalAuthorization;
    readonly draft: OnePasswordSaveDraft;
    readonly secret: SecretHandle;
    readonly checkpoint: OnePasswordCheckpoint;
    readonly privateRecovery?: true;
  }): Promise<SaveResult> {
    let dispatched = false;
    try {
      if (!authorized(authorization, "save_new")) {
        return { outcome: refused("scope_revoked") };
      }
      if (!this.#matchesPurpose(privateRecovery)) {
        return { outcome: refused("recovery_not_confirmed") };
      }
      const { title, username } = draft;
      if (!validDraft({ title, username })) {
        return { outcome: refused("invalid_selection") };
      }
      const denied = await this.#blacklist();
      if (denied) {
        return { outcome: refused(denied) };
      }
      const tag = operationTag(authorization.request.operationId);
      const recovery = privateRecovery === true;
      const key = titleKey(title);
      let sameTitle = false;
      for (const item of await this.#list()) {
        if (item.vaultId !== this.#vault.vaultId) {
          return { outcome: refused("provider_unavailable") };
        }
        if (item.tags.includes(tag)) {
          return { outcome: refused("reconciliation_required") };
        }
        sameTitle ||= titleKey(item.title) === key;
      }
      if (sameTitle) {
        return { outcome: refused("item_exists") };
      }
      const result = await secret.use<SaveResult>(authorization, "save", async (bytes) => {
        let password: string;
        try {
          password = utf8.decode(bytes);
        } catch {
          return { outcome: refused("unsupported_item") };
        }
        if (/^otpauth:/iu.test(password)) {
          return { outcome: refused("unsupported_item") };
        }
        const params: ItemCreateParams = {
          vaultId: this.#vault.vaultId,
          category: ItemCategory.Login,
          title,
          tags: recovery ? [tag, privateRecoveryTag] : [tag],
          fields: [
            { id: "username", title: "username", fieldType: ItemFieldType.Text, value: username },
            {
              id: passwordFieldId,
              title: "password",
              fieldType: ItemFieldType.Concealed,
              value: password,
            },
          ],
        };
        const blocked = await this.#blacklist();
        if (blocked) {
          return { outcome: refused(blocked) };
        }
        const recorded = await this.#checkpoint(authorization, checkpoint, "save");
        const liveAtCreate = live(authorization);
        if (!recorded || !liveAtCreate) {
          return { outcome: refused(liveAtCreate ? "storage_unavailable" : "scope_revoked") };
        }
        dispatched = true;
        const item = await this.#sdk.items.create(params);
        const snapshot = this.#snapshot(item);
        if (!(snapshot && this.#matchesSave(item, title, tag, recovery))) {
          return { outcome: unknownSave };
        }
        const credential = simpleCredential(item);
        if (credential?.username !== username || credential.password !== password) {
          return { outcome: unknownSave };
        }
        return { outcome: { state: "saved", evidence: "provider_receipt" }, snapshot };
      });
      return result ?? { outcome: refused("invalid_selection") };
    } catch {
      return { outcome: dispatched ? unknownSave : refused("provider_unavailable") };
    } finally {
      secret.discard();
    }
  }

  #matchesSave(item: Item, title: string, tag: string, privateRecovery: boolean): boolean {
    return (
      item.title === title &&
      item.category === ItemCategory.Login &&
      matchesSaveTags(item.tags, tag, privateRecovery) &&
      item.websites.length === 0
    );
  }

  // Integration only invokes this read-only path after fresh authorization for
  // an unresolved, durably recorded dispatch. No match is not proof of no write.
  async reconcileSave({
    authorization,
    operationId,
    draft,
    privateRecovery,
  }: {
    readonly authorization: LocalAuthorization;
    readonly operationId: OperationId;
    readonly draft: OnePasswordSaveDraft;
    readonly privateRecovery?: true;
  }): Promise<SaveResult> {
    try {
      if (!authorized(authorization, "save_new")) {
        return { outcome: refused("scope_revoked") };
      }
      if (!this.#matchesPurpose(privateRecovery)) {
        return { outcome: refused("recovery_not_confirmed") };
      }
      const { title, username } = draft;
      if (!validDraft({ title, username })) {
        return { outcome: refused("invalid_selection") };
      }
      const denied = await this.#blacklist();
      if (denied) {
        return { outcome: refused(denied) };
      }
      const tag = operationTag(operationId);
      let candidate: ItemOverview | undefined;
      for (const item of await this.#list()) {
        if (item.vaultId !== this.#vault.vaultId) {
          return { outcome: unknownSave };
        }
        if (!item.tags.includes(tag)) {
          continue;
        }
        if (candidate) {
          return { outcome: unknownSave };
        }
        candidate = item;
      }
      if (
        !candidate ||
        candidate.state !== ItemState.Active ||
        candidate.title !== title ||
        candidate.category !== ItemCategory.Login
      ) {
        return { outcome: unknownSave };
      }
      const ref = ItemRef.onePassword(this.#vault, candidate.id);
      if (!ref) {
        return { outcome: unknownSave };
      }
      // Do not recover a later edit or infer uniqueness from an untagged title.
      const fetched = await this.#read(ref, authorization, 1);
      if (!live(authorization)) {
        return { outcome: refused("scope_revoked") };
      }
      if (!fetched.ok) {
        return { outcome: fetched.code === "blacklisted" ? refused(fetched.code) : unknownSave };
      }
      if (
        !this.#matchesSave(fetched.value.item, title, tag, privateRecovery === true) ||
        fetched.value.credential.username !== username
      ) {
        return { outcome: unknownSave };
      }
      return {
        outcome: { state: "saved", evidence: "reconciled" },
        snapshot: fetched.value.snapshot,
      };
    } catch {
      return { outcome: unknownSave };
    }
  }

  async #privateRoute(mailbox: string): Promise<LocalResult<OnePasswordPrivateRoute>> {
    try {
      const route = await this.#shareCapability?.privateRoute(mailbox);
      if (!route) {
        return failure("transport_unavailable");
      }
      const denied = routeRefusal(route, mailbox);
      return denied ? failure(denied) : success(route);
    } catch {
      return failure("transport_unavailable");
    }
  }

  async #eligibility(snapshot: ItemSnapshot): Promise<string | undefined> {
    try {
      const current = await this.#shareCapability?.checkEligibility(snapshot);
      if (current && plain(current.revision, 200)) {
        return current.revision;
      }
    } catch {
      return undefined;
    }
    return undefined;
  }

  async #prepare(
    selection: OnePasswordShareSelection,
    signal?: AbortSignal,
  ): Promise<LocalResult<PreparedShare>> {
    if (signal?.aborted) {
      return failure("scope_revoked");
    }
    if (!this.#matchesPurpose(selection.privateRecovery)) {
      return failure("recovery_not_confirmed");
    }
    const { snapshot, mailbox, ttlSeconds, viewLimit } = selection;
    if (
      !Number.isSafeInteger(snapshot.revision) ||
      snapshot.revision < 1 ||
      ttlSeconds !== SHARE_TTL_SECONDS ||
      viewLimit !== 1
    ) {
      return failure("invalid_selection");
    }
    if (!validMailbox(mailbox)) {
      return failure("recipient_mismatch");
    }
    if (!this.#shareCapability) {
      return failure("provider_policy");
    }
    const itemId = this.#scopedItemId(snapshot.ref);
    if (!itemId) {
      return failure("invalid_selection");
    }
    const denied = await this.#blacklist(itemId);
    if (signal?.aborted) {
      return failure("scope_revoked");
    }
    if (denied) {
      return failure(denied);
    }
    const route = await this.#privateRoute(mailbox);
    if (signal?.aborted) {
      return failure("scope_revoked");
    }
    if (!route.ok) {
      return route;
    }
    const eligibilityRevision = await this.#eligibility(snapshot);
    if (signal?.aborted) {
      return failure("scope_revoked");
    }
    if (!eligibilityRevision) {
      return failure("provider_policy");
    }
    const shares = this.#sdk.items.shares;
    let policy: ItemShareAccountPolicy;
    let stamp: string | undefined;
    let recipients: ValidRecipient[];
    try {
      policy = await shares.getAccountPolicy(this.#vault.vaultId, itemId);
      if (signal?.aborted) {
        return failure("scope_revoked");
      }
      stamp = policyStamp(policy);
      if (!stamp) {
        return failure("provider_policy");
      }
    } catch {
      return failure("provider_policy");
    }
    try {
      recipients = await shares.validateRecipients(policy, [mailbox]);
    } catch {
      return failure("provider_policy");
    }
    if (signal?.aborted) {
      return failure("scope_revoked");
    }
    const recipient =
      Array.isArray(recipients) && recipients.length === 1 ? recipients[0] : undefined;
    if (recipient?.type !== "Email" || recipient.parameters?.email !== mailbox) {
      return failure("recipient_mismatch");
    }
    return success({
      policy,
      policyStamp: stamp,
      recipient,
      route: route.value,
      eligibilityRevision,
    });
  }

  async prepareShare(
    request: ActionRequest,
    selection: OnePasswordShareSelection,
    signal?: AbortSignal,
  ): Promise<LocalResult<OnePasswordShareApproval>> {
    try {
      if (request.action !== "share_recipient" || request.provider !== "1password") {
        return failure("invalid_selection");
      }
      const boundRequest = Object.freeze({ ...request });
      const snapshot = Object.freeze({
        ref: selection.snapshot.ref,
        revision: selection.snapshot.revision,
      });
      const { mailbox, ttlSeconds, viewLimit, privateRecovery } = selection;
      const prepared = await this.#prepare(
        {
          snapshot,
          mailbox,
          ttlSeconds,
          viewLimit,
          ...(privateRecovery ? { privateRecovery } : {}),
        },
        signal,
      );
      if (!prepared.ok) {
        return prepared;
      }
      const { route, policyStamp, eligibilityRevision } = prepared.value;
      const denied = routeRefusal(route, mailbox);
      if (denied) {
        return failure(denied);
      }
      if (signal?.aborted) {
        return failure("scope_revoked");
      }
      const approval = new ShareApproval(snapshot, mailbox, route.id, privateRecovery);
      this.#approvals.set(approval, { request: boundRequest, policyStamp, eligibilityRevision });
      return success(approval);
    } catch {
      return failure("provider_unavailable");
    }
  }

  // `share_created` persists provider evidence even if delivery is no longer
  // allowed. `deliver` durably reserves the single transport attempt.
  async shareRecipient({
    authorization,
    approval,
    checkpoint,
  }: {
    readonly authorization: LocalAuthorization;
    readonly approval: OnePasswordShareApproval;
    readonly checkpoint: OnePasswordCheckpoint;
  }): Promise<Outcome> {
    const binding = this.#approvals.get(approval);
    this.#approvals.delete(approval);
    let dispatched = false;
    let created = false;
    let transportAttempted = false;
    try {
      if (
        !(binding && authorized(authorization, "share_recipient")) ||
        binding.request.version !== authorization.request.version ||
        binding.request.operationId !== authorization.request.operationId ||
        binding.request.selectionId !== authorization.request.selectionId
      ) {
        return refused("approval_denied");
      }
      if (!this.#matchesPurpose(approval.privateRecovery)) {
        return refused("recovery_not_confirmed");
      }
      const read = await this.#read(
        approval.snapshot.ref,
        authorization,
        approval.snapshot.revision,
      );
      if (!read.ok) {
        return refused(read.code);
      }
      const { item } = read.value;
      if (item.tags.includes(privateRecoveryTag) !== (approval.privateRecovery === true)) {
        return refused("recovery_not_confirmed");
      }
      // Retain the checked content independently of the SDK's returned object.
      const checkedItem = structuredClone(item);
      const prepared = await this.#prepare(approval, authorization.signal);
      if (!prepared.ok) {
        return refused(prepared.code);
      }
      const { policy, policyStamp, recipient, route, eligibilityRevision } = prepared.value;
      if (
        policyStamp !== binding.policyStamp ||
        eligibilityRevision !== binding.eligibilityRevision
      ) {
        return refused("provider_policy");
      }
      const blocked = await this.#blacklist(item.id);
      if (blocked) {
        return refused(blocked);
      }
      const routeBeforeDispatch = routeRefusal(route, approval.mailbox, approval.routeId);
      if (routeBeforeDispatch) {
        return refused(routeBeforeDispatch);
      }
      const dispatchRecorded = await this.#checkpoint(authorization, checkpoint, "create_share");
      if (!live(authorization)) {
        return refused("scope_revoked");
      }
      const routeAfterDispatch = routeRefusal(route, approval.mailbox, approval.routeId);
      if (routeAfterDispatch || !dispatchRecorded) {
        return refused(routeAfterDispatch ?? "storage_unavailable");
      }
      const fresh = await this.#read(
        approval.snapshot.ref,
        authorization,
        approval.snapshot.revision,
      );
      if (!fresh.ok) {
        return refused(fresh.code);
      }
      if (!isDeepStrictEqual(checkedItem, fresh.value.item)) {
        return refused("stale_snapshot");
      }
      const routeBeforeMint = routeRefusal(route, approval.mailbox, approval.routeId);
      if (!live(authorization)) {
        return refused("scope_revoked");
      }
      if (routeBeforeMint) {
        return refused(routeBeforeMint);
      }
      // This last local read is not atomic with the provider's create. The
      // independent eligibility proof must still establish enforcement at create.
      dispatched = true;
      const link = await this.#sdk.items.shares.create(fresh.value.item, policy, {
        recipients: [{ type: "Email", parameters: { email: recipient.parameters.email } }],
        expireAfter: ItemShareDuration.OneHour,
        oneTimeOnly: true,
      });
      if (!validProviderLink(link)) {
        return unknownShare;
      }
      created = true;
      if (!((await checkpoint("share_created")) && live(authorization))) {
        return shareCreated("not_attempted");
      }
      if (
        (await this.#blacklist(item.id)) ||
        (await this.#eligibility(read.value.snapshot)) !== eligibilityRevision
      ) {
        return shareCreated("not_attempted");
      }
      if (
        !live(authorization) ||
        routeRefusal(route, approval.mailbox, approval.routeId) ||
        !(await checkpoint("deliver")) ||
        !live(authorization) ||
        routeRefusal(route, approval.mailbox, approval.routeId)
      ) {
        return shareCreated("not_attempted");
      }
      transportAttempted = true;
      const evidence = await route.send(link, authorization.signal);
      return shareCreated(
        evidence?.mailbox === approval.mailbox &&
          (evidence.kind === "accepted" || evidence.kind === "delivered")
          ? evidence.kind
          : "unknown",
      );
    } catch {
      if (created) {
        return shareCreated(transportAttempted ? "unknown" : "not_attempted");
      }
      return dispatched ? unknownShare : refused("provider_unavailable");
    }
  }

  async #checkpoint(
    authorization: LocalAuthorization,
    checkpoint: OnePasswordCheckpoint,
    stage: "save" | "create_share",
  ) {
    try {
      return live(authorization) && (await checkpoint(stage));
    } catch {
      return false;
    }
  }
}

export type VerifiedDesktopWorker = (vault: OnePasswordVault) => Promise<boolean>;

// The native caller must separately prove the enrolled Mac, fresh local
// authorization and a dedicated process with SDK diagnostics kept out of the
// control plane. SDK desktop auth grants process/account access, not that proof.
// The published JS SDK supports Node.js; Bun loads its declarations and runs
// synthetic bindings here, but is not a certified desktop authentication host.
// This factory deliberately does not enable shares: no approved real permission
// and transport capability exists at this boundary.
export async function connectDesktopOnePassword(
  profile: OnePasswordProfile,
  verifyWorker?: VerifiedDesktopWorker,
): Promise<LocalResult<OnePasswordAdapter>> {
  if (process.platform !== "darwin" || process.versions["bun"] !== undefined || !verifyWorker) {
    return failure("not_configured");
  }
  try {
    const { accountId, vaultId } = profile.vault;
    const { purpose, checkBlacklist } = profile;
    const vault = Object.freeze({ accountId, vaultId });
    if (
      !(itemIdPattern.test(accountId) && itemIdPattern.test(vaultId)) ||
      (purpose !== "ordinary" && purpose !== "private_recovery") ||
      (await verifyWorker(vault)) !== true
    ) {
      return failure("not_configured");
    }
    const client = await createClient({
      auth: new DesktopAuth(accountId),
      integrationName: "Overlord Mac Vault Actions",
      integrationVersion: "1.0.0",
    });
    return success(new OnePasswordAdapter(client, { vault, purpose, checkBlacklist }));
  } catch {
    return failure("provider_unavailable");
  }
}
