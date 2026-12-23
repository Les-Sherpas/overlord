import type { ActionRequest, Provider } from "./contract.ts";

export interface OnePasswordVault {
  readonly accountId: string;
  readonly vaultId: string;
}

type BitwardenOwner =
  | { readonly kind: "personal"; readonly folderId?: string }
  | {
      readonly kind: "organization";
      readonly organizationId: string;
      readonly collectionIds: readonly string[];
    };

type ItemIdentity =
  | { readonly provider: "1password"; readonly vault: OnePasswordVault; readonly itemId: string }
  | {
      readonly provider: "bitwarden";
      readonly server: string;
      readonly accountId: string;
      readonly owner: BitwardenOwner;
      readonly itemId: string;
    };

function onePasswordId(value: string): boolean {
  return value.length === 26 && /^[a-z0-9]{26}$/u.test(value);
}

// A stable local identity only: knowing it neither resolves a field nor authorizes an action.
export class ItemRef {
  readonly #identity: ItemIdentity;

  private constructor(identity: ItemIdentity) {
    this.#identity = identity;
  }

  static onePassword(vault: OnePasswordVault, itemId: string): ItemRef | undefined {
    if (
      !(onePasswordId(vault.accountId) && onePasswordId(vault.vaultId) && onePasswordId(itemId))
    ) {
      return;
    }
    return new ItemRef({ provider: "1password", vault: Object.freeze({ ...vault }), itemId });
  }

  static bitwarden(
    server: string,
    accountId: string,
    owner: BitwardenOwner,
    itemId: string,
  ): ItemRef | undefined {
    const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/u;
    const valid = (value: string): boolean => value.length === 36 && uuid.test(value);
    if (!URL.canParse(server)) {
      return;
    }
    const url = new URL(server);
    if (
      url.protocol !== "https:" ||
      url.href !== `${url.origin}/` ||
      !valid(accountId) ||
      !valid(itemId)
    ) {
      return;
    }
    if (owner.kind === "organization") {
      if (
        !valid(owner.organizationId) ||
        owner.collectionIds.length === 0 ||
        !owner.collectionIds.every(valid)
      ) {
        return;
      }
      if (new Set(owner.collectionIds).size !== owner.collectionIds.length) {
        return;
      }
      owner = Object.freeze({
        ...owner,
        collectionIds: Object.freeze([...owner.collectionIds].sort()),
      });
    } else {
      if (owner.folderId !== undefined && !valid(owner.folderId)) {
        return;
      }
      owner = Object.freeze({ ...owner });
    }
    return new ItemRef({ provider: "bitwarden", server: url.origin, accountId, owner, itemId });
  }

  get provider(): Provider {
    return this.#identity.provider;
  }

  onePasswordIdentity(): { readonly vault: OnePasswordVault; readonly itemId: string } | undefined {
    if (this.#identity.provider !== "1password") {
      return;
    }
    return { vault: this.#identity.vault, itemId: this.#identity.itemId };
  }

  toJSON(): never {
    throw new TypeError("item identity is local-only");
  }
}

export interface ItemSnapshot {
  readonly ref: ItemRef;
  readonly revision: number;
}

export type SecretPurpose = "save" | "authenticate_dba" | "rotate_and_verify";

// Constructed by the action owner only, after validating native identity and
// one-use approval. An operation's copyable wire correlation cannot redeem it.
export interface LocalAuthorization {
  readonly request: ActionRequest;
  readonly nodeId: string;
  readonly workspace: string;
  readonly session: string;
  readonly signal: AbortSignal;
  valid(): boolean;
}

const MAX_SECRET_BYTES = 64 * 1024;

// Owns one bounded buffer, not a string or a bearer name. `use` consumes it
// before any callback and wipes this allocation even on cancellation/error.
export class SecretHandle {
  #bytes: Uint8Array | undefined;
  readonly #authorization: LocalAuthorization;
  readonly #purpose: SecretPurpose;
  #wipe: (() => void) | undefined;

  private constructor(
    bytes: Uint8Array,
    authorization: LocalAuthorization,
    purpose: SecretPurpose,
  ) {
    this.#bytes = bytes;
    this.#authorization = authorization;
    this.#purpose = purpose;
    const wipe = (): void => {
      bytes.fill(0);
      this.#bytes = undefined;
      this.#wipe = undefined;
      authorization.signal.removeEventListener("abort", wipe);
    };
    this.#wipe = wipe;
    authorization.signal.addEventListener("abort", wipe, { once: true });
  }

  static create(
    bytes: Uint8Array,
    authorization: LocalAuthorization,
    purpose: SecretPurpose,
  ): SecretHandle | undefined {
    const action = authorization.request.action;
    const scoped =
      (purpose === "save" && action === "save_new") ||
      (purpose === "authenticate_dba" &&
        (action === "inspect_database" || action === "rotate_database")) ||
      (purpose === "rotate_and_verify" && action === "rotate_database");
    if (
      !scoped ||
      authorization.signal.aborted ||
      !authorization.valid() ||
      bytes.byteLength === 0 ||
      bytes.byteLength > MAX_SECRET_BYTES
    ) {
      bytes.fill(0);
      return;
    }
    return new SecretHandle(bytes, authorization, purpose);
  }

  async use<T>(
    authorization: LocalAuthorization,
    purpose: SecretPurpose,
    consume: (bytes: Uint8Array) => Promise<T>,
  ): Promise<T | undefined> {
    const bytes = this.#bytes;
    this.#bytes = undefined;
    if (!bytes) {
      return;
    }
    try {
      if (
        authorization !== this.#authorization ||
        purpose !== this.#purpose ||
        authorization.signal.aborted ||
        !authorization.valid()
      ) {
        return;
      }
      return await consume(bytes);
    } finally {
      this.discard();
    }
  }

  discard(): void {
    this.#wipe?.();
  }

  toJSON(): never {
    throw new TypeError("secret handle is local-only");
  }
}
