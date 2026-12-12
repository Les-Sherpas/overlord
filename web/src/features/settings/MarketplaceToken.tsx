/**
 * A private marketplace's token in Settings → Plugins: which secret of Settings → Security git sends when omp clones
 * the marketplace. The value never reaches the page: the select names a secret, shown by scope, name and last 4
 * characters.
 */

import type { TokenSecret, TokenView } from "@overlord/api/plugins/query";
import { settingsQuery } from "@overlord/api/settings/query";
import {
  tokenChoices,
  tokenValue,
  useMarketplaceTokens,
} from "@overlord/core/plugins/marketplaceToken";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Callout } from "./Callout";
import { MarketplaceRow } from "./MarketplaceRow";
import { PART_HEADING, ROW_LIST } from "./Row";

/** The token select: no token, or one of the stored secrets; `current` stays listed once its secret is unset. */
export function TokenSelect({
  id,
  label,
  project,
  current,
  value,
  disabled,
  className,
  onChange,
}: {
  readonly id: string;
  readonly label: string;
  readonly project: string;
  readonly current: TokenView | null;
  readonly value: TokenSecret | null;
  readonly disabled: boolean;
  readonly className?: string;
  readonly onChange: (secret: TokenSecret | null) => void;
}) {
  const settings = useQuery(settingsQuery(project));
  const choices = tokenChoices(settings.data?.rows ?? [], current);
  return (
    <Select
      items={choices}
      onValueChange={(next) => onChange(choices.find((c) => c.value === next)?.secret ?? null)}
      value={tokenValue(value)}
    >
      {/* On a phone it takes what its line leaves and cuts its label, never widening the row or the page. */}
      <SelectTrigger
        aria-label={label}
        className={cn(
          "w-auto min-w-48 max-w-full max-md:min-w-0 max-md:flex-1 max-md:[contain:inline-size]",
          className,
        )}
        disabled={disabled}
        id={id}
      >
        <SelectValue className="min-w-0 truncate" />
      </SelectTrigger>
      <SelectContent className="w-auto min-w-(--anchor-width)">
        {choices.map((choice) => (
          <SelectItem key={choice.value} value={choice.value}>
            {choice.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

/** One marketplace's token (when its source can take one) and its refresh, drawn inside its row. */
export function MarketplaceTokenControls({
  project,
  name,
  takesToken,
  token,
  busy,
  onToken,
  onRefresh,
}: {
  readonly project: string;
  readonly name: string;
  readonly takesToken: boolean;
  readonly token: TokenView | null;
  readonly busy: boolean;
  readonly onToken: (secret: TokenSecret | null) => void;
  readonly onRefresh: () => void;
}) {
  const id = `marketplace-token-${name}`;
  return (
    <div className="flex flex-wrap items-center gap-2">
      {takesToken ? (
        // On a phone the token's select takes a full line under its label: beside it, the label of the stored secret
        // is cut to a few characters.
        <div className="flex items-center gap-2 max-md:basis-full max-md:flex-col max-md:items-stretch max-md:gap-1">
          <label className="text-muted-foreground text-xs" htmlFor={id}>
            Token
          </label>
          <TokenSelect
            className="max-md:w-full max-md:flex-none"
            current={token}
            disabled={busy}
            id={id}
            label={`Token of ${name}`}
            onChange={onToken}
            project={project}
            value={token}
          />
        </div>
      ) : null}
      <Button disabled={busy} onClick={onRefresh} size="sm" variant="outline">
        Refresh
      </Button>
    </div>
  );
}

/** The marketplaces omp knows, each with its token and its refresh: Settings → Skills' part for the skills' sources. */
export function MarketplaceTokens({ project }: { readonly project: string }) {
  const page = useMarketplaceTokens(project);
  if (page.readError !== null) {
    return (
      <Callout title="Marketplaces not read" tone="fault">
        {page.readError}
      </Callout>
    );
  }
  if (page.marketplaces === undefined || page.marketplaces.length === 0) {
    return null;
  }
  return (
    <section aria-labelledby="skills-marketplaces" className="flex flex-col gap-2">
      <h3 className={PART_HEADING} id="skills-marketplaces">
        Marketplaces
      </h3>
      {page.failure === null ? null : (
        <Callout title="Not done" tone="fault">
          {page.failure}
        </Callout>
      )}
      <ul aria-label="Marketplaces" className={ROW_LIST}>
        {page.marketplaces.map((m) => (
          <MarketplaceRow key={m.name} marketplace={m}>
            <MarketplaceTokenControls
              busy={page.busy}
              name={m.name}
              onRefresh={() => page.refresh(m.name)}
              onToken={(token) => page.setToken(m.name, token)}
              project={project}
              takesToken={m.takes_token}
              token={m.token}
            />
          </MarketplaceRow>
        ))}
      </ul>
      {page.notice === null ? null : (
        <p className="px-1 text-muted-foreground text-sm" role="status">
          {page.notice}
        </p>
      )}
    </section>
  );
}
