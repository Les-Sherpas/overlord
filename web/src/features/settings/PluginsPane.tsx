/**
 * Settings → Plugins: omp's marketplaces (Overlord's own offered while omp has none from its source), then every plugin
 * they offer with one switch each, filtered by words and source, and the settings plugins declare. The switch, Remove
 * and Upgrade are omp's and reach every omp the user runs; Show here and Review are Overlord's. The rules are
 * `@overlord/core/settings/plugins`'.
 */

import { messageOf } from "@overlord/api/errors";
import type { PluginView, TokenSecret } from "@overlord/api/plugins/query";
import {
  pluginSettingsQuery,
  pluginsQuery,
  type SettingDecl,
  useSetPluginSetting,
} from "@overlord/api/plugins/query";
import { draftOf, parseDraft, type SettingValue } from "@overlord/core/plugins/settings";
import {
  ALL_PLUGIN_SOURCES,
  type PluginEntry,
  pluginSources,
  shownPlugins,
  standingOf,
  usePluginsPage,
} from "@overlord/core/settings/plugins";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { EllipsisIcon, Trash2Icon } from "lucide-react";
import { useId, useState } from "react";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { ConsentDialog } from "@/features/plugins/ConsentDialog";
import { Callout } from "./Callout";
import { MarketplaceRow } from "./MarketplaceRow";
import { MarketplaceTokenControls, TokenSelect } from "./MarketplaceToken";
import { PART_HEADING, ROW_LIST } from "./Row";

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
    <li className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3.5 text-sm">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5 max-md:basis-full">
        <span className="font-medium">Overlord's plugins</span>
        <span className="text-muted-foreground text-xs wrap-anywhere">{source} · not added</span>
      </div>
      <TokenSelect
        current={null}
        disabled={busy}
        id="plugin-offered-token"
        label={`Token for ${source}`}
        onChange={setToken}
        project={project}
        value={token}
      />
      <Button disabled={busy} onClick={() => onAdd(token)} size="sm">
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
        aria-label="Marketplace to add"
        className="min-w-40 flex-1 max-md:basis-full"
        onChange={(e) => setSource(e.target.value)}
        placeholder="owner/repo, a git URL or a local path"
        value={source}
      />
      <TokenSelect
        current={null}
        disabled={busy}
        id="plugin-add-token"
        label="Token for the marketplace to add"
        onChange={setToken}
        project={project}
        value={token}
      />
      <Button disabled={busy || source.trim() === ""} size="sm" type="submit" variant="outline">
        Add marketplace
      </Button>
    </form>
  );
}

function PluginsFilter({
  sources,
  source,
  onSource,
  query,
  onQuery,
}: {
  readonly sources: readonly string[];
  readonly source: string;
  readonly onSource: (source: string) => void;
  readonly query: string;
  readonly onQuery: (query: string) => void;
}) {
  const options = [
    { label: "All sources", value: ALL_PLUGIN_SOURCES },
    ...sources.map((s) => ({ label: s, value: s })),
  ];
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Input
        aria-label="Filter plugins"
        className="min-w-40 flex-1"
        onChange={(e) => onQuery(e.target.value)}
        placeholder="Filter by name or description"
        type="search"
        value={query}
      />
      <Select
        items={options}
        onValueChange={(value) => onSource(value ?? ALL_PLUGIN_SOURCES)}
        value={source}
      >
        <SelectTrigger aria-label="Source" className="w-44 max-w-full">
          <SelectValue className="min-w-0">
            {(value: string | null) => (
              <span className="truncate">
                {options.find((o) => o.value === value)?.label ?? value}
              </span>
            )}
          </SelectValue>
        </SelectTrigger>
        <SelectContent>
          {options.map((o) => (
            <SelectItem key={o.value} value={o.value}>
              {o.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}

/** One plugin: its name, version and one line of its description, what holds it back, its source, then its controls. */
function PluginRow({
  entry,
  busy,
  onOn,
  onReview,
  onShown,
  onUpgrade,
  onRemove,
}: {
  readonly entry: PluginEntry;
  readonly busy: boolean;
  readonly onOn: (on: boolean) => void;
  readonly onReview: () => void;
  readonly onShown: (shown: boolean) => void;
  readonly onUpgrade: () => void;
  readonly onRemove: () => void;
}) {
  const plugin = entry.overlord;
  const standing = standingOf(entry);
  const ok = plugin?.state.kind === "ok";
  const reviewable =
    ok &&
    (plugin.permissions.length > 0 ||
      plugin.components.skills.length > 0 ||
      plugin.components.mcp_servers.length > 0);
  const needsReview = ok && plugin.grant === "needs_review";
  const screens = ok && plugin.screens.length > 0;
  const upgradable = entry.installed && entry.managed && plugin?.source.kind !== "npm";
  const menu = (reviewable && !needsReview) || screens || upgradable;
  return (
    // On a phone the name and its facts take the first line whole and the controls go under them, as a settings row
    // does: side by side they would squeeze the name to nothing.
    <li className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3 text-sm">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5 max-md:basis-full">
        <span className="flex min-w-0 items-baseline gap-2">
          <span
            className={cn(
              "truncate font-medium max-md:whitespace-normal max-md:wrap-anywhere",
              !entry.on && "text-muted-foreground",
            )}
          >
            {entry.name}
          </span>
          {entry.version === null ? null : (
            <span className="shrink-0 text-muted-foreground text-xs tabular-nums">
              {entry.version}
            </span>
          )}
        </span>
        {entry.description === null ? null : (
          <span
            className="truncate text-muted-foreground text-xs max-md:whitespace-normal"
            title={entry.description}
          >
            {entry.description}
          </span>
        )}
        {standing === null && !(screens && !plugin.shown) ? null : (
          <span className="text-muted-foreground text-xs">
            {[standing, screens && !plugin.shown ? "hidden here" : null]
              .filter((s) => s !== null)
              .join(" · ")}
          </span>
        )}
        {plugin?.state.kind === "invalid" ? (
          <ul className="text-muted-foreground text-xs">
            {plugin.state.errors.map((e) => (
              <li className="wrap-anywhere" key={e.pointer}>
                <code>{e.pointer}</code>: {e.message}
              </li>
            ))}
          </ul>
        ) : null}
      </div>
      <Badge className="max-w-32 shrink-0 truncate" variant="secondary">
        {entry.from}
      </Badge>
      <fieldset aria-label={`${entry.name} controls`} className="ms-auto flex items-center gap-2">
        {needsReview ? (
          <Button disabled={busy} onClick={onReview} size="sm">
            Review
          </Button>
        ) : null}
        {menu ? (
          <DropdownMenu>
            <DropdownMenuTrigger
              render={
                <Button
                  aria-label={`More actions for ${entry.name}`}
                  disabled={busy}
                  size="icon-sm"
                  variant="ghost"
                />
              }
            >
              <EllipsisIcon aria-hidden="true" />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-auto min-w-40">
              {reviewable && !needsReview ? (
                <DropdownMenuItem onClick={onReview}>Review permissions</DropdownMenuItem>
              ) : null}
              {screens ? (
                <DropdownMenuItem onClick={() => onShown(!plugin.shown)}>
                  {plugin.shown ? "Hide here" : "Show here"}
                </DropdownMenuItem>
              ) : null}
              {upgradable ? <DropdownMenuItem onClick={onUpgrade}>Upgrade</DropdownMenuItem> : null}
            </DropdownMenuContent>
          </DropdownMenu>
        ) : null}
        {entry.installed && entry.managed ? (
          <Button
            aria-label={`Remove ${entry.name}`}
            className="text-destructive hover:text-destructive"
            disabled={busy}
            onClick={onRemove}
            size="icon-sm"
            variant="ghost"
          >
            <Trash2Icon aria-hidden="true" />
          </Button>
        ) : null}
        <Switch
          aria-label={`${entry.name} on`}
          checked={entry.on}
          disabled={busy || !entry.managed}
          onCheckedChange={onOn}
        />
      </fieldset>
    </li>
  );
}

/** The plugin whose consent is open: asked from its row, or after its install, when it still needs one. */
type Review = { readonly id: string; readonly afterInstall: boolean };

export function PluginsPane({ project }: { readonly project: string }) {
  const [review, setReview] = useState<Review | null>(null);
  const page = usePluginsPage(project, (id) => setReview({ afterInstall: true, id }));
  const [source, setSource] = useState(ALL_PLUGIN_SOURCES);
  const [query, setQuery] = useState("");
  const [removing, setRemoving] = useState<PluginEntry | null>(null);
  const { busy, entries, marketplaces } = page;
  const offered = marketplaces?.offered ?? null;
  const shown = entries === undefined ? [] : shownPlugins(entries, source, query);
  const reviewed: PluginView | undefined = page.installed.find(
    (plugin) =>
      plugin.id === review?.id && (!review.afterInstall || plugin.grant === "needs_review"),
  );
  return (
    <div className="flex flex-col gap-4">
      <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
        Plugins come from omp's marketplaces and are shared with every omp you run.
      </p>
      {page.failure === null ? null : (
        <Callout title="Not done" tone="fault">
          {page.failure}
        </Callout>
      )}
      <section aria-labelledby="plugins-marketplaces" className="flex flex-col gap-2">
        <h3 className={PART_HEADING} id="plugins-marketplaces">
          Marketplaces
        </h3>
        {page.marketplacesError !== null ? (
          <Callout title="Marketplaces not read" tone="fault">
            {page.marketplacesError}
          </Callout>
        ) : marketplaces === undefined ? (
          <p className="px-1 text-muted-foreground text-sm">Reading omp's marketplaces…</p>
        ) : marketplaces.marketplaces.length === 0 && offered === null ? null : (
          <ul aria-label="Marketplaces" className={ROW_LIST}>
            {marketplaces.marketplaces.map((m) => (
              <MarketplaceRow key={m.name} marketplace={m}>
                <MarketplaceTokenControls
                  busy={busy}
                  name={m.name}
                  onRefresh={() => page.refreshMarketplace(m.name)}
                  onToken={(token) => page.setMarketplaceToken(m.name, token)}
                  project={project}
                  takesToken={m.takes_token}
                  token={m.token}
                />
              </MarketplaceRow>
            ))}
            {offered === null ? null : (
              <OfferedRow
                busy={busy}
                onAdd={(token) => void page.addMarketplace(offered, token)}
                project={project}
                source={offered}
              />
            )}
          </ul>
        )}
        <AddMarketplace busy={busy} onAdd={page.addMarketplace} project={project} />
        {page.added === null ? null : (
          <p className="px-1 text-muted-foreground text-sm" role="status">
            {page.added}
          </p>
        )}
      </section>
      <section aria-labelledby="plugins-list" className="flex flex-col gap-2">
        <h3 className={PART_HEADING} id="plugins-list">
          Plugins
        </h3>
        {page.pluginsError === null ? null : (
          <Callout title="Plugins not read" tone="fault">
            {page.pluginsError}
          </Callout>
        )}
        {entries === undefined ? (
          <p className="px-1 text-muted-foreground text-sm">Reading the plugins…</p>
        ) : entries.length === 0 ? (
          <p className="px-1 text-muted-foreground text-sm">
            No plugin yet: add a marketplace above.
          </p>
        ) : (
          <>
            <PluginsFilter
              onQuery={setQuery}
              onSource={setSource}
              query={query}
              source={source}
              sources={pluginSources(entries)}
            />
            {shown.length === 0 ? (
              <p className="px-1 text-muted-foreground text-sm">No plugin matches the filter.</p>
            ) : (
              <ul aria-label="Plugins" className={ROW_LIST}>
                {shown.map((entry) => (
                  <PluginRow
                    busy={busy}
                    entry={entry}
                    key={entry.id}
                    onOn={(on) => page.setOn(entry, on)}
                    onRemove={() => setRemoving(entry)}
                    onReview={() => setReview({ afterInstall: false, id: entry.id })}
                    onShown={(next) => page.setShown(entry.id, next)}
                    onUpgrade={() => page.upgrade(entry.id)}
                  />
                ))}
              </ul>
            )}
          </>
        )}
      </section>
      {reviewed === undefined ? null : (
        <ConsentDialog
          onOpenChange={(open) => {
            if (!open) setReview(null);
          }}
          open
          plugin={reviewed}
        />
      )}
      <AlertDialog
        onOpenChange={(open) => {
          if (!open) setRemoving(null);
        }}
        open={removing !== null}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Remove {removing?.name}?</AlertDialogTitle>
            <AlertDialogDescription>
              omp uninstalls the plugin for every omp you run, and Overlord forgets its consent,
              settings and hidden places. Its skills and MCP servers stop loading in sessions.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Keep it</AlertDialogCancel>
            <Button
              onClick={() => {
                const target = removing;
                setRemoving(null);
                if (target !== null) {
                  void page.remove(target.id);
                }
              }}
              variant="destructive"
            >
              Remove
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      <PluginSettingsPane project={project} />
    </div>
  );
}

type Change = (key: string, value: SettingValue) => void;

function TextField({
  decl,
  value,
  busy,
  onChange,
}: {
  readonly decl: SettingDecl;
  readonly value: unknown;
  readonly busy: boolean;
  readonly onChange: Change;
}) {
  const stored = draftOf(decl, value);
  const [typed, setTyped] = useState<string | null>(null);
  const draft = typed ?? stored;
  const parsed = parseDraft(decl, draft);
  const errorId = useId();
  const dirty = draft !== stored;
  return (
    <form
      className="flex flex-col gap-1"
      onSubmit={(e) => {
        e.preventDefault();
        if (parsed.ok && dirty) {
          onChange(decl.key, parsed.value);
          setTyped(null);
        }
      }}
    >
      <div className="flex items-center gap-2">
        <Input
          aria-describedby={parsed.ok ? undefined : errorId}
          aria-invalid={!parsed.ok}
          aria-label={decl.title}
          className="w-56 max-w-full"
          disabled={busy}
          inputMode={decl.type === "number" ? "decimal" : undefined}
          onChange={(e) => setTyped(e.target.value)}
          value={draft}
        />
        <Button disabled={busy || !dirty || !parsed.ok} size="sm" type="submit" variant="outline">
          Save
        </Button>
      </div>
      {parsed.ok ? null : (
        <p className="text-muted-foreground text-xs" id={errorId}>
          {parsed.message}
        </p>
      )}
    </form>
  );
}

function SettingRow({
  decl,
  value,
  busy,
  onChange,
}: {
  readonly decl: SettingDecl;
  readonly value: unknown;
  readonly busy: boolean;
  readonly onChange: Change;
}) {
  return (
    <li className="flex items-center justify-between gap-3 px-4 py-3 text-sm">
      <span className="min-w-0 flex-1 truncate font-medium">{decl.title}</span>
      {decl.type === "switch" ? (
        <Switch
          aria-label={decl.title}
          checked={value === true}
          disabled={busy}
          onCheckedChange={(on) => onChange(decl.key, on)}
        />
      ) : decl.type === "choice" ? (
        <Select
          items={decl.options}
          onValueChange={(next) => onChange(decl.key, next ?? null)}
          value={typeof value === "string" ? value : null}
        >
          <SelectTrigger aria-label={decl.title} className="w-44 max-w-full" disabled={busy}>
            <SelectValue placeholder="Not chosen" />
          </SelectTrigger>
          <SelectContent>
            {decl.options.map((option) => (
              <SelectItem key={option.value} value={option.value}>
                {option.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      ) : (
        <TextField busy={busy} decl={decl} onChange={onChange} value={value} />
      )}
    </li>
  );
}

function PluginSettings({
  plugin,
  project,
}: {
  readonly plugin: PluginView;
  readonly project: string;
}) {
  const read = useQuery(pluginSettingsQuery(project, plugin.id));
  const write = useSetPluginSetting(project, plugin.id);
  const values: Readonly<Record<string, unknown>> = read.data?.values ?? {};
  return (
    <section aria-label={`${plugin.name} settings`} className="flex flex-col gap-2">
      <h4 className="px-1 font-medium text-sm">{plugin.name}</h4>
      {read.isError ? (
        <p className="text-muted-foreground text-sm">Settings not read: {messageOf(read.error)}</p>
      ) : (
        <ul aria-label={`${plugin.name} settings`} className={ROW_LIST}>
          {plugin.settings.map((decl) => (
            <SettingRow
              busy={write.isPending || read.data === undefined}
              decl={decl}
              key={decl.key}
              onChange={(key, value) => write.mutate({ key, value })}
              value={values[decl.key]}
            />
          ))}
        </ul>
      )}
      {write.isError ? (
        <p className="text-muted-foreground text-sm" role="alert">
          Not saved: {messageOf(write.error)}
        </p>
      ) : null}
    </section>
  );
}

/** The settings of each installed plugin that declares some; nothing when none does. */
export function PluginSettingsPane({ project }: { readonly project: string }) {
  const plugins = useQuery(pluginsQuery(project));
  const declaring = (plugins.data?.plugins ?? []).filter(
    (plugin) => plugin.state.kind === "ok" && plugin.settings.length > 0,
  );
  if (declaring.length === 0) {
    return null;
  }
  return (
    <section aria-labelledby="plugins-settings" className="flex flex-col gap-4">
      <h3 className={PART_HEADING} id="plugins-settings">
        Plugin settings
      </h3>
      {declaring.map((plugin) => (
        <PluginSettings key={plugin.id} plugin={plugin} project={project} />
      ))}
    </section>
  );
}
