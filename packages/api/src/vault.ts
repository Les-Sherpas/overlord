import { queryOptions } from "@tanstack/react-query";
import { getApiVaultQueryKey } from "./client/@tanstack/react-query.gen";
import { getApiVault } from "./client/sdk.gen";
import type { GetApiVaultResponse } from "./client/types.gen";
import { sdkQuery } from "./query";

/** `GET /api/vault`: each enrolled node with its vault capabilities, and every open window. */
export type VaultView = GetApiVaultResponse;
export type VaultNodeView = VaultView["nodes"][number];
export type VaultWindowView = VaultView["windows"][number];
export type VaultProvider = VaultWindowView["provider"];
/** An item a session asked a vault node to create, as its audit row tells it: never a value. */
export type VaultWriteView = VaultView["writes"][number];

/** How often Settings → Vault reads again: a node's capabilities and online state move with its 15 s `load`. */
export const VAULT_REFRESH_MS = 15_000;

/** Settings → Vault's read, again every {@link VAULT_REFRESH_MS} while the pane is open. */
export const vaultQuery = queryOptions({
  ...sdkQuery(getApiVault, getApiVaultQueryKey)(),
  refetchInterval: VAULT_REFRESH_MS,
});

const CAPABILITY_PREFIX = "vault:";

/** The vaults a node can open a window on (`vault:1password` → `1password`); its other capabilities left out. */
export function vaultCapabilities(node: VaultNodeView): string[] {
  return node.capabilities
    .filter((c) => c.startsWith(CAPABILITY_PREFIX))
    .map((c) => c.slice(CAPABILITY_PREFIX.length));
}
