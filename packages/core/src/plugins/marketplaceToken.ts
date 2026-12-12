/**
 * A private marketplace's token as Settings → Plugins and Settings → Skills offer it: a choice among the secrets of Settings → Security,
 * never a value. The marketplace names a secret; overlordd hands its value to omp's git at each clone.
 */
import type { SettingRow, TokenSecret, TokenView } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  marketplacesQuery,
  type PluginActionOutcome,
  usePluginActions,
} from "@overlord/api/plugins/query";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { outcomeText } from "../settings/plugins";
import { scopeName } from "../settings/rows";

/** One entry of the token select: its value, its words, and the secret it names (null: no token). */
export interface TokenChoice {
  readonly value: string;
  readonly label: string;
  readonly secret: TokenSecret | null;
}

/** The select's value for no token; a secret's value is `<scope>/<NAME>`, which no secret name contains. */
export const NO_TOKEN = "none";

/** The select's value for `secret`, or {@link NO_TOKEN}. */
export function tokenValue(secret: TokenSecret | TokenView | null | undefined): string {
  return secret ? `${secret.scope}/${secret.name}` : NO_TOKEN;
}

/** A secret in words: its scope, its name, then its last 4 characters or that it is not set. */
export function tokenLabel(token: TokenView): string {
  const tail = token.stored ? (token.hint === null ? "" : ` · …${token.hint}`) : " · not set";
  return `${scopeName(token.scope)} · ${token.name}${tail}`;
}

/**
 * No token, then every stored secret of the settings rows (`secret.<scope>.<NAME>`) in their order, then `current`
 * when it names a secret that is not among them (unset, or removed since).
 */
export function tokenChoices(
  rows: readonly SettingRow[],
  current: TokenView | null | undefined,
): TokenChoice[] {
  const stored = rows.flatMap((row): TokenView[] =>
    row.sealed?.stored
      ? [{ hint: row.sealed.hint, name: row.label, scope: row.sealed.scope, stored: true }]
      : [],
  );
  if (current && !stored.some((s) => tokenValue(s) === tokenValue(current))) stored.push(current);
  return [
    { label: "No token", secret: null, value: NO_TOKEN },
    ...stored.map((token) => ({
      label: tokenLabel(token),
      secret: { name: token.name, scope: token.scope },
      value: tokenValue(token),
    })),
  ];
}

/**
 * The marketplaces omp knows with their tokens, for a page other than Settings → Plugins: name a token, refresh, and
 * the failure or the answer of the last action.
 */
export function useMarketplaceTokens(project: string) {
  const marketplaces = useQuery(marketplacesQuery());
  const actions = usePluginActions(project);
  const [failure, setFailure] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const run = async (action: () => Promise<PluginActionOutcome | undefined>) => {
    setFailure(null);
    setNotice(null);
    try {
      const outcome = await action();
      if (outcome !== undefined) setNotice(outcomeText(outcome));
    } catch (error) {
      setFailure(messageOf(error));
    }
  };
  return {
    busy: actions.setMarketplaceToken.isPending || actions.refreshMarketplace.isPending,
    failure,
    marketplaces: marketplaces.data?.marketplaces,
    notice,
    readError: marketplaces.error === null ? null : messageOf(marketplaces.error),
    refresh: (name: string) => void run(() => actions.refreshMarketplace.mutateAsync(name)),
    setToken: (name: string, token: TokenSecret | null) =>
      void run(async () => {
        await actions.setMarketplaceToken.mutateAsync({ name, token });
        return undefined;
      }),
  };
}
