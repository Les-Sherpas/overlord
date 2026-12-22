/**
 * Settings → Integrations → Plugins: every plugin omp's marketplaces offer with one switch each, filtered by words and source, and
 * the settings plugins declare. The switch, Remove and Upgrade are omp's and reach every omp the user runs; Show here
 * and Review are Overlord's. The marketplaces themselves are Settings → Integrations → Marketplaces'. The rules are
 * `@overlord/core/settings/plugins`'.
 */

import { messageOf } from "@overlord/api/errors";
import type { PluginView } from "@overlord/api/plugins/query";
import {
  type PluginGithubTokenView,
  pluginGithubTokenQuery,
  pluginSettingSuggestionsQuery,
  pluginSettingsQuery,
  pluginsQuery,
  type SettingDecl,
  type SettingSuggestion,
  useSetPluginGithubToken,
  useSetPluginSetting,
} from "@overlord/api/plugins/query";
import {
  type GithubProblemView,
  githubProblems,
  githubTokenAnchor,
  NEW_TOKEN_URL,
  pluginSettingsAnchor,
} from "@overlord/core/plugins/githubProblem";
import {
  draftOf,
  parseDraft,
  rankSuggestions,
  type SettingValue,
  suggestionOf,
} from "@overlord/core/plugins/settings";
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
import { useEffect, useId, useState } from "react";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { InlineCode } from "@/components/atoms/InlineCode";
import { Input } from "@/components/atoms/Input";
import { SectionHeading } from "@/components/atoms/SectionHeading";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/atoms/Select";
import { Switch } from "@/components/atoms/Switch";
import { Tip } from "@/components/atoms/Tooltip";
import { Callout } from "@/components/molecules/Callout";
import { CopyButton } from "@/components/molecules/CopyButton";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/molecules/Dialog";
import { Field } from "@/components/molecules/Field";
import {
  Combobox,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
} from "@/components/organisms/Combobox";
import { ConfirmDialog } from "@/components/organisms/ConfirmDialog";
import { EgressAccess } from "@/features/egress/EgressAccess";
import { ConsentDialog } from "@/features/plugins/ConsentDialog";
import { ManageMarketplaces } from "./MarketplacesPane";
import { ROW_LIST } from "./Row";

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
  project,
  onOn,
  onReview,
  onShown,
  onUpgrade,
  onRemove,
}: {
  readonly entry: PluginEntry;
  readonly busy: boolean;
  readonly project: string;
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
          <Tip text={entry.description}>
            <span className="truncate text-muted-foreground text-xs max-md:whitespace-normal">
              {entry.description}
            </span>
          </Tip>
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
        {plugin === undefined ? null : (
          <EgressAccess className="-ms-1" owner={`plugin:${plugin.id}`} project={project} />
        )}
      </div>
      <Badge className="max-w-32 shrink-0 truncate" variant="secondary">
        {entry.from}
      </Badge>
      <fieldset aria-label={`${entry.name} controls`} className="ms-auto flex items-center gap-2">
        {needsReview ? (
          <Button disabled={busy} onClick={onReview} size="dense">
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
                  size="dense"
                  iconOnly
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
            size="dense"
            iconOnly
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
  const shown = entries === undefined ? [] : shownPlugins(entries, source, query);
  const reviewed: PluginView | undefined = page.installed.find(
    (plugin) =>
      plugin.id === review?.id && (!review.afterInstall || plugin.grant === "needs_review"),
  );
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-1">
        <p className="max-w-measure text-pretty text-muted-foreground text-sm">
          Plugins are shared with every omp you run.
        </p>
        <ManageMarketplaces count={marketplaces?.marketplaces.length} onSection={onSection} />
      </div>
      {page.failure === null ? null : (
        <Callout title="Not done" tone="fault">
          {page.failure}
        </Callout>
      )}
      {page.marketplacesError === null ? null : (
        <Callout title="Marketplaces not read" tone="fault">
          {page.marketplacesError}
        </Callout>
      )}
      <section aria-labelledby="plugins-list" className="flex flex-col gap-2">
        <SectionHeading as="h3" className="px-1" size="2xs" tracking="wide" id="plugins-list">
          Plugins
        </SectionHeading>
        {page.pluginsError === null ? null : (
          <Callout title="Plugins not read" tone="fault">
            {page.pluginsError}
          </Callout>
        )}
        {entries === undefined ? (
          <p className="px-1 text-muted-foreground text-sm">Reading the plugins…</p>
        ) : entries.length === 0 ? (
          <p className="px-1 text-muted-foreground text-sm">
            No plugin yet: add a marketplace in Marketplaces.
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
                    project={project}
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
      <ConfirmDialog
        cancelLabel="Keep it"
        confirmLabel="Remove"
        description="omp uninstalls the plugin for every omp you run, and Overlord forgets its consent, settings and hidden places. Its skills and MCP servers stop loading in sessions."
        destructive
        onConfirm={() => {
          const target = removing;
          setRemoving(null);
          if (target !== null) {
            void page.remove(target.id);
          }
        }}
        onOpenChange={(open) => {
          if (!open) setRemoving(null);
        }}
        open={removing !== null}
        title={`Remove ${removing?.name}?`}
      />
      <PluginSettingsPane key={project} project={project} />
    </div>
  );
}

type Change = (key: string, value: SettingValue, onSaved?: () => void) => void;

function useSettingDraft(decl: SettingDecl, value: unknown, onChange: Change) {
  const stored = draftOf(decl, value);
  // Compare edit identity, not text: a later edit may have come back to the same text.
  const [edit, setEdit] = useState<{ readonly text: string } | null>(null);
  const draft = edit?.text ?? stored;
  const update = (text: string) => {
    const next = { text };
    setEdit(next);
    return next;
  };
  return {
    draft,
    dirty: draft !== stored,
    stored,
    save: (value: SettingValue, submitted = edit) =>
      onChange(decl.key, value, () =>
        setEdit((current) => (current === submitted ? null : current)),
      ),
    update,
  };
}

function TextField({
  decl,
  value,
  busy,
  loading,
  onChange,
}: {
  readonly decl: SettingDecl;
  readonly value: unknown;
  readonly busy: boolean;
  readonly loading: boolean;
  readonly onChange: Change;
}) {
  const { dirty, draft, save, update } = useSettingDraft(decl, value, onChange);
  const parsed = parseDraft(decl, draft);
  const errorId = useId();
  return (
    <form
      className="flex flex-col gap-1"
      onSubmit={(e) => {
        e.preventDefault();
        if (!busy && parsed.ok && dirty) {
          save(parsed.value);
        }
      }}
    >
      <div className="flex items-center gap-2">
        <Input
          aria-describedby={parsed.ok ? undefined : errorId}
          aria-invalid={!parsed.ok}
          aria-label={decl.title}
          className="w-56 max-w-full"
          disabled={loading}
          inputMode={decl.type === "number" ? "decimal" : undefined}
          onChange={(e) => update(e.target.value)}
          value={draft}
        />
        <Button
          disabled={busy || !dirty || !parsed.ok}
          size="dense"
          type="submit"
          variant="outline"
        >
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

/**
 * A text setting that offers suggestions: a combobox that narrows them to the closest matches as the user types and
 * writes the one picked at once. What is typed still saves with Save when it fits the declaration, so a value no
 * suggestion lists works too, and the field stays usable while the suggestions are read or cannot be.
 */
function SuggestField({
  decl,
  value,
  busy,
  loading,
  onChange,
  project,
  pluginId,
  onUseToken,
}: {
  readonly decl: SettingDecl;
  readonly value: unknown;
  readonly busy: boolean;
  readonly onChange: Change;
  readonly project: string;
  readonly pluginId: string;
  readonly onUseToken: (() => void) | null;
  readonly loading: boolean;
}) {
  const { dirty, draft, save, stored, update } = useSettingDraft(decl, value, onChange);
  const parsed = parseDraft(decl, draft);
  const errorId = useId();
  const read = useQuery(pluginSettingSuggestionsQuery(project, pluginId, decl.key));
  const offered = read.data?.suggestions ?? [];
  const ranked = rankSuggestions(offered, dirty ? draft : "");
  const named = suggestionOf(offered, draft);
  // A draft that still matches suggestions is a search, not a value yet: its validation error waits until none match.
  const invalid = !parsed.ok && ranked.length === 0;
  const noMatch = read.isPending
    ? "Reading the projects…"
    : read.isError
      ? `Projects not read: ${messageOf(read.error)}`
      : "No project matches.";
  const problems = githubProblems(read.data?.problems ?? []);
  return (
    <>
      <form
        className="flex flex-col gap-1"
        onSubmit={(e) => {
          e.preventDefault();
          if (!busy && parsed.ok && dirty) {
            save(parsed.value);
          }
        }}
      >
        <div className="flex items-center gap-2">
          <Combobox
            filter={null}
            inputValue={draft}
            items={ranked}
            itemToStringLabel={(s) => s.value}
            onInputValueChange={(next, details) => {
              // Closing the list can report a reset to the selected item; that is not an edit.
              if (details.reason === "input-change") {
                update(next);
              }
            }}
            onValueChange={(picked) => {
              if (!busy && picked !== null) {
                save(picked.value, update(picked.value));
              }
            }}
            value={suggestionOf(offered, stored) ?? null}
          >
            <ComboboxInput
              aria-describedby={invalid ? errorId : undefined}
              aria-invalid={invalid}
              aria-label={decl.title}
              autoCapitalize="none"
              autoCorrect="off"
              className="w-56 max-w-full"
              disabled={loading}
              placeholder="Search the projects"
              spellCheck={false}
            />
            <ComboboxContent className="min-w-72">
              <ComboboxEmpty>{noMatch}</ComboboxEmpty>
              <ComboboxList aria-label={`${decl.title} suggestions`}>
                {(s: SettingSuggestion) => (
                  <ComboboxItem disabled={busy} key={s.value} value={s}>
                    <span className="flex min-w-0 flex-col">
                      <span>{s.label}</span>
                      <span className="font-mono text-muted-foreground text-xs [overflow-wrap:anywhere]">
                        {s.detail}
                      </span>
                    </span>
                  </ComboboxItem>
                )}
              </ComboboxList>
            </ComboboxContent>
          </Combobox>
          <Button
            disabled={busy || !dirty || !parsed.ok}
            size="dense"
            type="submit"
            variant="outline"
          >
            Save
          </Button>
        </div>
        {invalid && !parsed.ok ? (
          <p className="text-muted-foreground text-xs" id={errorId}>
            {parsed.message}
          </p>
        ) : null}
        {parsed.ok && named !== undefined ? (
          <p className="text-muted-foreground text-xs">{named.label}</p>
        ) : null}
      </form>
      {problems.length === 0 ? null : (
        <div className="flex basis-full flex-col gap-2">
          {problems.map((problem) => (
            <GithubProblem key={problem.key} onUseToken={onUseToken} problem={problem} />
          ))}
        </div>
      )}
    </>
  );
}

/** One GitHub read that failed: whose token, why in plain words, then the fix (a command, a page, another token). */
function GithubProblem({
  problem,
  onUseToken,
}: {
  readonly problem: GithubProblemView;
  readonly onUseToken: (() => void) | null;
}) {
  return (
    <Callout title={problem.title} tone="fault">
      <p>{`${problem.cause.charAt(0).toUpperCase()}${problem.cause.slice(1)}.`}</p>
      {problem.command === null ? null : (
        <p className="flex items-start gap-2">
          <InlineCode className="min-w-0 flex-1 select-all py-1">{problem.command}</InlineCode>
          <CopyButton label="the command" size="inline" text={problem.command} />
        </p>
      )}
      {problem.link === null ? null : (
        <p>
          <a
            className="underline"
            href={problem.link.href}
            rel="noopener noreferrer"
            target="_blank"
          >
            Open the App's installation
          </a>
          , then {problem.link.steps}.
        </p>
      )}
      {problem.tokenHelps && onUseToken !== null ? (
        <p>
          <Button onClick={onUseToken} size="dense" variant="outline">
            Use another token
          </Button>
        </p>
      ) : null}
      <details className="text-muted-foreground text-xs">
        <summary className="w-fit cursor-pointer py-1">Details</summary>
        <p className="whitespace-pre-wrap font-mono [overflow-wrap:anywhere]">{problem.message}</p>
      </details>
    </Callout>
  );
}

function SettingRow({
  decl,
  value,
  busy,
  loading,
  onChange,
  project,
  pluginId,
  onUseToken,
}: {
  readonly decl: SettingDecl;
  readonly value: unknown;
  readonly busy: boolean;
  readonly onChange: Change;
  readonly project: string;
  readonly pluginId: string;
  readonly onUseToken: (() => void) | null;
  readonly loading: boolean;
}) {
  const disabled = busy || loading;
  return (
    <li className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 text-sm">
      <span className="min-w-0 flex-1 truncate font-medium">{decl.title}</span>
      {decl.type === "switch" ? (
        <Switch
          aria-label={decl.title}
          checked={value === true}
          disabled={disabled}
          onCheckedChange={(on) => onChange(decl.key, on)}
        />
      ) : decl.type === "choice" ? (
        <Select
          items={decl.options}
          onValueChange={(next) => onChange(decl.key, next ?? null)}
          value={typeof value === "string" ? value : null}
        >
          <SelectTrigger aria-label={decl.title} className="w-44 max-w-full" disabled={disabled}>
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
      ) : decl.type === "text" && decl.suggest != null ? (
        <SuggestField
          busy={disabled}
          decl={decl}
          loading={loading}
          onChange={onChange}
          onUseToken={onUseToken}
          pluginId={pluginId}
          project={project}
          value={value}
        />
      ) : (
        <TextField
          busy={disabled}
          decl={decl}
          loading={loading}
          onChange={onChange}
          value={value}
        />
      )}
    </li>
  );
}

/** Whether `plugin` reads GitHub: its settings then carry a GitHub token of its own. */
function readsGithub(plugin: PluginView): boolean {
  return plugin.permissions.some((permission) => permission.kind === "github.read");
}

/**
 * The dialog that sets or replaces a plugin's own GitHub token. The value goes to overlordd, which seals it in the
 * secrets and never shows it again: the field is a password field and is emptied on close.
 */
function GithubTokenDialog({
  plugin,
  replacing,
  open,
  onOpenChange,
  saving,
  failure,
  onSave,
}: {
  readonly plugin: PluginView;
  readonly replacing: boolean;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly saving: boolean;
  readonly failure: string | null;
  readonly onSave: (token: string) => void;
}) {
  const [token, setToken] = useState("");
  const formId = useId();
  // Controlled closes (Cancel and save) need not notify the dialog's onOpenChange.
  if (!open && token !== "") {
    setToken("");
  }
  return (
    <Dialog onOpenChange={onOpenChange} open={open}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>
            {replacing ? "Replace" : "Set"} {plugin.name}'s GitHub token
          </DialogTitle>
          <DialogDescription>
            {plugin.name} reads GitHub with this token instead of Overlord's accounts. Overlord
            keeps it in its secrets and never shows it again.
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-3"
          id={formId}
          onSubmit={(e) => {
            e.preventDefault();
            if (token.trim() !== "") {
              onSave(token.trim());
            }
          }}
        >
          <Field
            hint={
              <>
                A classic token with repo, read:org and read:project.{" "}
                <a
                  className="underline"
                  href={NEW_TOKEN_URL}
                  rel="noopener noreferrer"
                  target="_blank"
                >
                  Create one on GitHub
                </a>
                .
              </>
            }
            label="Token"
          >
            {(attrs) => (
              <Input
                autoComplete="off"
                {...attrs}
                disabled={saving}
                onChange={(e) => setToken(e.target.value)}
                spellCheck={false}
                type="password"
                value={token}
              />
            )}
          </Field>
          {failure === null ? null : <ErrorLine>Not saved: {failure}</ErrorLine>}
          <DialogFooter>
            <Button onClick={() => onOpenChange(false)} type="button" variant="outline">
              Cancel
            </Button>
            <Button disabled={saving || token.trim() === ""} type="submit">
              Save
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

/** What a set token reads as, in words: who it is, then its scopes (none listed for a fine-grained token). */
function tokenFacts(view: PluginGithubTokenView): string {
  const scopes = view.classic
    ? view.scopes.length === 0
      ? "no scope"
      : view.scopes.join(", ")
    : "fine-grained token";
  return [view.login === null ? null : `Reads as @${view.login}`, scopes]
    .filter((fact) => fact !== null)
    .join(" · ");
}

/** A plugin's own GitHub token: unset (its reads use Overlord's accounts), or who it reads as and what it lacks. */
function GithubTokenRow({
  plugin,
  busy,
  onSet,
  onRemove,
}: {
  readonly plugin: PluginView;
  readonly busy: boolean;
  readonly onSet: () => void;
  readonly onRemove: () => void;
}) {
  const read = useQuery(pluginGithubTokenQuery(plugin.id));
  const view = read.data;
  return (
    <li
      className="flex scroll-mt-4 flex-wrap items-center justify-between gap-3 px-4 py-3 text-sm"
      id={githubTokenAnchor(plugin.id)}
    >
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="font-medium">GitHub token</span>
        <span className="text-muted-foreground text-xs">
          {read.isError
            ? `Token not read: ${messageOf(read.error)}`
            : view === undefined
              ? "Reading the token…"
              : view.set
                ? tokenFacts(view)
                : "Uses Overlord's GitHub accounts"}
        </span>
        {view?.set && view.hint !== null ? (
          <span className="font-mono text-muted-foreground text-xs">…{view.hint}</span>
        ) : null}
        {view?.set && view.problem !== null ? (
          <span className="text-muted-foreground text-xs">
            GitHub couldn't tell who it is: {view.problem}
          </span>
        ) : null}
      </div>
      {view?.set ? (
        <span className="flex items-center gap-2">
          <Button disabled={busy} onClick={onSet} size="dense" variant="outline">
            Replace
          </Button>
          <Button disabled={busy} onClick={onRemove} size="dense" variant="outline">
            Remove
          </Button>
        </span>
      ) : (
        <Button disabled={busy || read.isPending} onClick={onSet} size="dense" variant="outline">
          Set token
        </Button>
      )}
      {view?.set && view.missing.length > 0 ? (
        // Its own line under the row: the callout's width cap would otherwise keep it beside the facts.
        <div className="basis-full">
          <Callout title={`Token lacks ${view.missing.join(", ")}`} tone="fault">
            <p>
              This token lacks {view.missing.join(", ")}: the board's columns can't be read.{" "}
              <a
                className="underline"
                href={NEW_TOKEN_URL}
                rel="noopener noreferrer"
                target="_blank"
              >
                Create a token with {view.missing.join(", ")}
              </a>
              .
            </p>
          </Callout>
        </div>
      ) : null}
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
  const github = readsGithub(plugin);
  const token = useQuery({ ...pluginGithubTokenQuery(plugin.id), enabled: github });
  const setToken = useSetPluginGithubToken(project, plugin.id);
  const [tokenOpen, setTokenOpen] = useState(false);
  const [removing, setRemoving] = useState(false);
  const values: Readonly<Record<string, unknown>> = read.data?.values ?? {};
  const anchor = pluginSettingsAnchor(plugin.id);
  // openSettings (contract 1.11) lands here with the plugin's anchor in the URL: its section is drawn once the plugin
  // list arrived, after the router's own scroll to the hash, so it scrolls itself into view.
  useEffect(() => {
    let linked: string;
    try {
      linked = decodeURIComponent(window.location.hash.slice(1));
    } catch {
      return; // A malformed fragment names no plugin.
    }
    if (linked === anchor) {
      document.getElementById(anchor)?.scrollIntoView({ block: "start" });
    }
  }, [anchor]);
  const openToken = () => {
    setToken.reset();
    setTokenOpen(true);
  };
  return (
    <section
      aria-label={`${plugin.name} settings`}
      className="flex scroll-mt-4 flex-col gap-2"
      id={anchor}
    >
      <h4 className="px-1 font-medium text-sm">{plugin.name}</h4>
      {read.isError ? (
        <p className="text-muted-foreground text-sm">Settings not read: {messageOf(read.error)}</p>
      ) : null}
      <ul aria-label={`${plugin.name} settings`} className={ROW_LIST}>
        {read.isError && read.data === undefined
          ? null
          : plugin.settings.map((decl) => (
              <SettingRow
                busy={write.isPending}
                decl={decl}
                key={decl.key}
                loading={read.data === undefined}
                onChange={(key, value, onSaved) =>
                  write.mutate({ key, value }, { onSuccess: () => onSaved?.() })
                }
                onUseToken={github ? openToken : null}
                pluginId={plugin.id}
                project={project}
                value={values[decl.key]}
              />
            ))}
        {github ? (
          <GithubTokenRow
            busy={setToken.isPending}
            onRemove={() => {
              setToken.reset();
              setRemoving(true);
            }}
            onSet={openToken}
            plugin={plugin}
          />
        ) : null}
      </ul>
      {write.isError ? <ErrorLine muted>Not saved: {messageOf(write.error)}</ErrorLine> : null}
      {setToken.isError && !tokenOpen ? (
        <ErrorLine muted>Token not removed: {messageOf(setToken.error)}</ErrorLine>
      ) : null}
      {github ? (
        <>
          <GithubTokenDialog
            failure={setToken.isError ? messageOf(setToken.error) : null}
            onOpenChange={setTokenOpen}
            onSave={(value) => setToken.mutate(value, { onSuccess: () => setTokenOpen(false) })}
            open={tokenOpen}
            plugin={plugin}
            replacing={token.data?.set === true}
            saving={setToken.isPending}
          />
          <ConfirmDialog
            cancelLabel="Keep it"
            confirmLabel="Remove"
            description={`${plugin.name} reads GitHub with Overlord's accounts again, and the token is deleted from Overlord's secrets.`}
            destructive
            onConfirm={() => {
              setRemoving(false);
              setToken.mutate(null);
            }}
            onOpenChange={setRemoving}
            open={removing}
            title={`Remove ${plugin.name}'s GitHub token?`}
          />
        </>
      ) : null}
    </section>
  );
}

/** The settings of each installed plugin that declares some or reads GitHub; nothing when none does. */
function PluginSettingsPane({ project }: { readonly project: string }) {
  const plugins = useQuery(pluginsQuery(project));
  const declaring = (plugins.data?.plugins ?? []).filter(
    (plugin) => plugin.state.kind === "ok" && (plugin.settings.length > 0 || readsGithub(plugin)),
  );
  if (declaring.length === 0) {
    return null;
  }
  return (
    <section aria-labelledby="plugins-settings" className="flex flex-col gap-4">
      <SectionHeading as="h3" className="px-1" size="2xs" tracking="wide" id="plugins-settings">
        Plugin settings
      </SectionHeading>
      {declaring.map((plugin) => (
        <PluginSettings key={plugin.id} plugin={plugin} project={project} />
      ))}
    </section>
  );
}
