/**
 * Settings → Integrations → Marketplaces: omp's marketplaces, each with what it provides, its token and its refresh, Overlord's own
 * offered while omp has none from its source, then the add form. Skills and Plugins link here with
 * {@link ManageMarketplaces}. The rules are `@overlord/core/settings/marketplaces`'.
 */

import type { TokenSecret } from "@overlord/api/plugins/query";
import {
  fromMarketplaces,
  MARKETPLACES_SECTION,
  marketplaceProvides,
  useMarketplacesPage,
} from "@overlord/core/settings/marketplaces";
import { useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import { SectionHeading } from "@/components/atoms/SectionHeading";
import { Callout } from "@/components/molecules/Callout";
import { MarketplaceRow } from "./MarketplaceRow";
import { MarketplaceTokenControls, TokenSelect } from "./MarketplaceToken";
import { LIST_ITEM, ROW_LIST } from "./Row";

/** Overlord's marketplace while omp has none from its source: a row of the marketplaces with its token and its Add. */
function OfferedRow({
  project,
  source,
  busy,
  onAdd,
}: {
  readonly project: string;
  readonly source: string;
  readonly busy: boolean;
  readonly onAdd: (token: TokenSecret | null) => void;
}) {
  const [token, setToken] = useState<TokenSecret | null>(null);
  return (
    <li className={LIST_ITEM}>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5 max-md:basis-full">
        <span className="font-medium">Overlord's plugins</span>
        <span className="text-muted-foreground text-xs wrap-anywhere">{source} · not added</span>
      </div>
      <TokenSelect
        current={null}
        disabled={busy}
        id="marketplace-offered-token"
        label={`Token for ${source}`}
        onChange={setToken}
        project={project}
        value={token}
      />
      <Button disabled={busy} onClick={() => onAdd(token)} size="dense">
        Add
      </Button>
    </li>
  );
}

/** The add form: a source, and the token git sends to it when the repository is private. */
function AddMarketplace({
  project,
  busy,
  onAdd,
}: {
  readonly project: string;
  readonly busy: boolean;
  readonly onAdd: (source: string, token: TokenSecret | null) => Promise<boolean>;
}) {
  const [source, setSource] = useState("");
  const [token, setToken] = useState<TokenSecret | null>(null);
  return (
    <form
      className="flex flex-wrap items-center gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        const submitted = source.trim();
        if (!busy && submitted !== "") {
          void onAdd(submitted, token).then((done) => {
            if (done) {
              setSource((current) => (current === source ? "" : current));
              setToken(null);
            }
          });
        }
      }}
    >
      {/* On a phone the source takes its line; the token and Add share the next. */}
      <Input
        aria-label="Marketplace to add"
        className="min-w-40 flex-1 max-md:basis-full"
        onChange={(e) => setSource(e.target.value)}
        placeholder="owner/repo, a git URL or a local path"
        value={source}
      />
      <TokenSelect
        current={null}
        disabled={busy}
        id="marketplace-add-token"
        label="Token for the marketplace to add"
        onChange={setToken}
        project={project}
        value={token}
      />
      <Button disabled={busy || source.trim() === ""} size="dense" type="submit" variant="outline">
        Add marketplace
      </Button>
    </form>
  );
}

/** The line above Skills' and Plugins' lists: how many marketplaces they come from, and the way to manage them. */
export function ManageMarketplaces({
  count,
  onSection,
}: {
  readonly count: number | undefined;
  readonly onSection: (id: string) => void;
}) {
  return (
    <p className="flex flex-wrap items-baseline gap-x-1.5 text-muted-foreground text-sm">
      {count === undefined ? null : (
        <>
          <span>{fromMarketplaces(count)}</span>
          <span aria-hidden="true">·</span>
        </>
      )}
      <Button
        className="h-auto p-0 text-sm"
        onClick={() => onSection(MARKETPLACES_SECTION)}
        variant="link"
      >
        Manage marketplaces
      </Button>
    </p>
  );
}

export function MarketplacesPane({ project }: { readonly project: string }) {
  const page = useMarketplacesPage(project);
  const { busy, marketplaces } = page;
  const offered = marketplaces?.offered ?? null;
  return (
    <div className="flex flex-col gap-4">
      <p className="max-w-measure text-pretty text-muted-foreground text-sm">
        A marketplace is a repository omp reads plugins from; a plugin can bring skills and MCP
        servers. Marketplaces are shared with every omp you run.
      </p>
      {page.failure === null ? null : (
        <Callout title="Not done" tone="fault">
          {page.failure}
        </Callout>
      )}
      {page.readError !== null ? (
        <Callout title="Marketplaces not read" tone="fault">
          {page.readError}
        </Callout>
      ) : marketplaces === undefined ? (
        <p className="px-1 text-muted-foreground text-sm">Reading omp's marketplaces…</p>
      ) : marketplaces.marketplaces.length === 0 && offered === null ? (
        <p className="px-1 text-muted-foreground text-sm">No marketplace yet: add one below.</p>
      ) : (
        <ul aria-label="Marketplaces" className={ROW_LIST}>
          {marketplaces.marketplaces.map((m) => (
            <MarketplaceRow
              key={m.name}
              marketplace={m}
              provides={marketplaceProvides(m, page.skills)}
            >
              <MarketplaceTokenControls
                busy={busy}
                name={m.name}
                onRefresh={() => page.refresh(m.name)}
                onToken={(token) => page.setToken(m.name, token)}
                project={project}
                takesToken={m.takes_token}
                token={m.token}
              />
            </MarketplaceRow>
          ))}
          {offered === null ? null : (
            <OfferedRow
              busy={busy}
              onAdd={(token) => void page.add(offered, token)}
              project={project}
              source={offered}
            />
          )}
        </ul>
      )}
      {page.notice === null ? null : (
        <p className="px-1 text-muted-foreground text-sm" role="status">
          {page.notice}
        </p>
      )}
      <section aria-labelledby="marketplaces-add" className="flex flex-col gap-2">
        <SectionHeading as="h3" className="px-1" size="2xs" tracking="wide" id="marketplaces-add">
          Add a marketplace
        </SectionHeading>
        <AddMarketplace busy={busy} onAdd={page.add} project={project} />
      </section>
    </div>
  );
}
