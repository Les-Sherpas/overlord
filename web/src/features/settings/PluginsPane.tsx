/**
 * Settings → Integrations → Plugins: every plugin omp's marketplaces offer with one switch each, filtered by words and source, and
 * the settings plugins declare. The switch, Remove and Upgrade are omp's and reach every omp the user runs; Show here
 * and Review are Overlord's. The marketplaces themselves are Settings → Integrations → Marketplaces'. The rules are
 * `@overlord/core/settings/plugins`'.
 */

import { messageOf } from "@overlord/api/errors";
import type { PluginView } from "@overlord/api/plugins/query";
import {
  pluginSettingsQuery,
  pluginsQuery,
  type SettingDecl,
  useSetPluginSetting,
} from "@overlord/api/plugins/query";
import { draftOf, parseDraft, type SettingValue } from "@overlord/core/plugins/settings";
import { MainModel } from "@overlord/core/settings/control";
import {
  ALL_PLUGIN_SOURCES,
  type PluginEntry,
  pluginSources,
  shownPlugins,
  standingOf,
  usePluginsPage,
} from "@overlord/core/settings/plugins";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { EllipsisIcon, Trash2Icon } from "lucide-react";
import { useContext, useId, useState } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import { Callout } from "@/components/panel/Callout";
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
import { ManageMarketplaces } from "./MarketplacesPane";
import { pluginsPaneText } from "./PluginsPane.i18n";
import { PART_HEADING, ROW_LIST } from "./Row";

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
    { label: pluginsPaneText("allSources"), value: ALL_PLUGIN_SOURCES },
    ...sources.map((s) => ({ label: s, value: s })),
  ];
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Input
        aria-label={pluginsPaneText("filter")}
        className="min-w-40 flex-1"
        onChange={(e) => onQuery(e.target.value)}
        placeholder={pluginsPaneText("filterPlaceholder")}
        type="search"
        value={query}
      />
      <Select
        items={options}
        onValueChange={(value) => onSource(value ?? ALL_PLUGIN_SOURCES)}
        value={source}
      >
        <SelectTrigger aria-label={pluginsPaneText("source")} className="w-44 max-w-full">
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
            {[standing, screens && !plugin.shown ? pluginsPaneText("hiddenHere") : null]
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
      <fieldset
        aria-label={pluginsPaneText("controls", { name: entry.name })}
        className="ms-auto flex items-center gap-2"
      >
        {needsReview ? (
          <Button disabled={busy} onClick={onReview} size="sm">
            {pluginsPaneText("review")}
          </Button>
        ) : null}
        {menu ? (
          <DropdownMenu>
            <DropdownMenuTrigger
              render={
                <Button
                  aria-label={pluginsPaneText("moreActions", { name: entry.name })}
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
                <DropdownMenuItem onClick={onReview}>
                  {pluginsPaneText("reviewPermissions")}
                </DropdownMenuItem>
              ) : null}
              {screens ? (
                <DropdownMenuItem onClick={() => onShown(!plugin.shown)}>
                  {pluginsPaneText(plugin.shown ? "hideHere" : "showHere")}
                </DropdownMenuItem>
              ) : null}
              {upgradable ? (
                <DropdownMenuItem onClick={onUpgrade}>
                  {pluginsPaneText("upgrade")}
                </DropdownMenuItem>
              ) : null}
            </DropdownMenuContent>
          </DropdownMenu>
        ) : null}
        {entry.installed && entry.managed ? (
          <Button
            aria-label={pluginsPaneText("removeName", { name: entry.name })}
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
          aria-label={pluginsPaneText("on", { name: entry.name })}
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

export function PluginsPane({
  project,
  onSection,
}: {
  readonly project: string;
  readonly onSection: (id: string) => void;
}) {
  const [review, setReview] = useState<Review | null>(null);
  const page = usePluginsPage(project, (id) => setReview({ afterInstall: true, id }));
  const [source, setSource] = useState(ALL_PLUGIN_SOURCES);
  const [query, setQuery] = useState("");
  const [removing, setRemoving] = useState<PluginEntry | null>(null);
  const { busy, entries, marketplaces } = page;
  const { vocab } = useContext(MainModel);
  const shown = entries === undefined ? [] : shownPlugins(entries, source, query);
  const reviewed: PluginView | undefined = page.installed.find(
    (plugin) =>
      plugin.id === review?.id && (!review.afterInstall || plugin.grant === "needs_review"),
  );
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-1">
        <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
          {pluginsPaneText("intro")}
        </p>
        <ManageMarketplaces count={marketplaces?.marketplaces.length} onSection={onSection} />
      </div>
      {page.failure === null ? null : (
        <Callout title={pluginsPaneText("notDone")} tone="fault">
          {page.failure}
        </Callout>
      )}
      {page.marketplacesError === null ? null : (
        <Callout title={pluginsPaneText("marketplacesNotRead")} tone="fault">
          {page.marketplacesError}
        </Callout>
      )}
      <section aria-labelledby="plugins-list" className="flex flex-col gap-2">
        <h3 className={PART_HEADING} id="plugins-list">
          {pluginsPaneText("list")}
        </h3>
        {page.pluginsError === null ? null : (
          <Callout title={pluginsPaneText("notRead")} tone="fault">
            {page.pluginsError}
          </Callout>
        )}
        {entries === undefined ? (
          <p className="px-1 text-muted-foreground text-sm">{pluginsPaneText("reading")}</p>
        ) : entries.length === 0 ? (
          <p className="px-1 text-muted-foreground text-sm">{pluginsPaneText("empty")}</p>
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
              <p className="px-1 text-muted-foreground text-sm">{pluginsPaneText("noMatch")}</p>
            ) : (
              <ul aria-label={pluginsPaneText("list")} className={ROW_LIST}>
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
          vocab={vocab}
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
            <AlertDialogTitle>
              {pluginsPaneText("removeTitle", { name: removing?.name ?? "" })}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {pluginsPaneText("removeDescription", {
                sessions: word(vocab, "session", { many: true }),
              })}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{pluginsPaneText("keep")}</AlertDialogCancel>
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
              {pluginsPaneText("remove")}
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
          // i18n-ignore: an inputMode value
          inputMode={decl.type === "number" ? "decimal" : undefined}
          onChange={(e) => setTyped(e.target.value)}
          value={draft}
        />
        <Button disabled={busy || !dirty || !parsed.ok} size="sm" type="submit" variant="outline">
          {pluginsPaneText("save")}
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
            <SelectValue placeholder={pluginsPaneText("notChosen")} />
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
    <section
      aria-label={pluginsPaneText("settingsOf", { name: plugin.name })}
      className="flex flex-col gap-2"
    >
      <h4 className="px-1 font-medium text-sm">{plugin.name}</h4>
      {read.isError ? (
        <p className="text-muted-foreground text-sm">
          {pluginsPaneText("settingsNotRead", { reason: messageOf(read.error) })}
        </p>
      ) : (
        <ul aria-label={pluginsPaneText("settingsOf", { name: plugin.name })} className={ROW_LIST}>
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
        <ErrorLine muted>
          {pluginsPaneText("notSaved", { reason: messageOf(write.error) })}
        </ErrorLine>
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
        {pluginsPaneText("settingsHeading")}
      </h3>
      {declaring.map((plugin) => (
        <PluginSettings key={plugin.id} plugin={plugin} project={project} />
      ))}
    </section>
  );
}
