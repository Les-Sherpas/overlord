/**
 * A private marketplace's token as Settings → Marketplaces offers it: a choice among the secrets of Settings → Security,
 * never a value. The marketplace names a secret; overlordd hands its value to omp's git at each clone.
 */
import type { SettingRow, TokenSecret, TokenView } from "@overlord/api/client/types.gen";
import { scopeName } from "../settings/rows";
import { marketplaceTokenText } from "./marketplaceToken.i18n";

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
  const tail = token.stored
    ? token.hint === null
      ? ""
      : ` · …${token.hint}`
    : marketplaceTokenText("notSet");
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
    { label: marketplaceTokenText("noToken"), secret: null, value: NO_TOKEN },
    ...stored.map((token) => ({
      label: tokenLabel(token),
      secret: { name: token.name, scope: token.scope },
      value: tokenValue(token),
    })),
  ];
}
