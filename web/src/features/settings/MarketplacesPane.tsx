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
import { Callout } from "@/components/panel/Callout";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { MarketplaceRow } from "./MarketplaceRow";
import { marketplacesText } from "./Marketplaces.i18n";
import { MarketplaceTokenControls, TokenSelect } from "./MarketplaceToken";
import { LIST_ITEM, PART_HEADING, ROW_LIST } from "./Row";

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
        <span className="font-medium">{marketplacesText("overlordPlugins")}</span>
        <span className="text-muted-foreground text-xs wrap-anywhere">
          {marketplacesText("notAdded", { source })}
        </span>
      </div>
      <TokenSelect
        current={null}
        disabled={busy}
        id="marketplace-offered-token"
        label={marketplacesText("tokenFor", { source })}
        onChange={setToken}
        project={project}
        value={token}
      />
      <Button disabled={busy} onClick={() => onAdd(token)} size="sm">
        {marketplacesText("add")}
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
        void onAdd(source.trim(), token).then((done) => {
          if (done) {
            setSource("");
            setToken(null);
          }
        });
      }}
    >
      {/* On a phone the source takes its line; the token and Add share the next. */}
      <Input
        aria-label={marketplacesText("addSource")}
        className="min-w-40 flex-1 max-md:basis-full"
        onChange={(e) => setSource(e.target.value)}
        placeholder={marketplacesText("addPlaceholder")}
        value={source}
      />
      <TokenSelect
        current={null}
        disabled={busy}
        id="marketplace-add-token"
        label={marketplacesText("addToken")}
        onChange={setToken}
        project={project}
        value={token}
      />
      <Button disabled={busy || source.trim() === ""} size="sm" type="submit" variant="outline">
        {marketplacesText("addMarketplace")}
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
        {marketplacesText("manage")}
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
      <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
        {marketplacesText("intro")}
      </p>
      {page.failure === null ? null : (
        <Callout title={marketplacesText("notDone")} tone="fault">
          {page.failure}
        </Callout>
      )}
      {page.readError !== null ? (
        <Callout title={marketplacesText("notRead")} tone="fault">
          {page.readError}
        </Callout>
      ) : marketplaces === undefined ? (
        <p className="px-1 text-muted-foreground text-sm">{marketplacesText("reading")}</p>
      ) : marketplaces.marketplaces.length === 0 && offered === null ? (
        <p className="px-1 text-muted-foreground text-sm">{marketplacesText("empty")}</p>
      ) : (
        <ul aria-label={marketplacesText("list")} className={ROW_LIST}>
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
        <h3 className={PART_HEADING} id="marketplaces-add">
          {marketplacesText("addHeading")}
        </h3>
        <AddMarketplace busy={busy} onAdd={page.add} project={project} />
      </section>
    </div>
  );
}
