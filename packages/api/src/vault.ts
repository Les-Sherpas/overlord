import { queryOptions, useMutation, useQueryClient } from "@tanstack/react-query";
import { getApiVaultQueryKey } from "./client/@tanstack/react-query.gen";
import { getApiVault, postApiVaultGrantsByGrantRevoke } from "./client/sdk.gen";
import type { GetApiVaultResponse } from "./client/types.gen";
import { sdkQuery } from "./query";

/** `GET /api/vault`: each enrolled node with its vault capabilities, and every open grant. */
export type VaultView = GetApiVaultResponse;
export type VaultNodeView = VaultView["nodes"][number];
export type VaultGrantView = VaultView["grants"][number];
export type VaultProvider = VaultGrantView["provider"];

/** How often Settings → Vault reads again: a node's capabilities and online state move with its 15 s `load`. */
export const VAULT_REFRESH_MS = 15_000;

/** Settings → Vault's read, again every {@link VAULT_REFRESH_MS} while the pane is open. */
export const vaultQuery = queryOptions({
  ...sdkQuery(getApiVault, getApiVaultQueryKey)(),
  refetchInterval: VAULT_REFRESH_MS,
});

const CAPABILITY_PREFIX = "vault:";

/** The vaults a node can open a grant on (`vault:1password` → `1password`); its other capabilities left out. */
export function vaultCapabilities(node: VaultNodeView): string[] {
  return node.capabilities
    .filter((c) => c.startsWith(CAPABILITY_PREFIX))
    .map((c) => c.slice(CAPABILITY_PREFIX.length));
}

/**
 * Closes a grant before its deadline (`POST /api/vault/grants/{grant}/revoke`): its node signs out of the vault. Answers
 * the vault as it stands after; rejects with overlordd's `{error}` for a grant already closed (404), a refusal (409),
 * a node not connected (503) or one that did not answer in time (504).
 */
export async function revokeVaultGrant(grant: string): Promise<VaultView> {
  return (await postApiVaultGrantsByGrantRevoke({ path: { grant }, throwOnError: true })).data;
}

/**
 * {@link revokeVaultGrant}, the vault's read replaced by its answer; a refusal reads the vault again, since a grant
 * already closed is the likeliest one.
 */
export function useRevokeVaultGrant() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: revokeVaultGrant,
    onError: () => queryClient.invalidateQueries({ queryKey: vaultQuery.queryKey }),
    onSuccess: (view) => queryClient.setQueryData(vaultQuery.queryKey, view),
  });
}
