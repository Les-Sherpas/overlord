/**
 * Settings → Plugins: every plugin omp's marketplaces offer and every other plugin omp installed that carries an
 * Overlord block, each with one switch. On installs a plugin omp lacks (`omp plugin install`) or turns on one it keeps
 * off; off turns it off (`omp plugin disable`), which keeps it installed with its consent and settings: removing it is
 * its own action, confirmed. A dev folder is Overlord's reading of a folder: always on, nothing to install. The
 * marketplaces themselves are Settings → Marketplaces' (`./marketplaces`).
 */
import { messageOf } from "@overlord/api/errors";
import {
  type MarketplacesView,
  marketplacesQuery,
  type PluginActionOutcome,
  type PluginView,
  pluginsQuery,
  usePluginActions,
} from "@overlord/api/plugins/query";
import { useQuery } from "@tanstack/react-query";
import { useContext, useState } from "react";
import { Announce } from "./announce";
import { pluginsCoreText } from "./plugins.i18n";

/** The source filter's value for every plugin; no marketplace name holds a `*`. */
export const ALL_PLUGIN_SOURCES = "*";

/** Where a plugin no marketplace lists comes from, as the list names it. */
export function devFolder(): string {
  return pluginsCoreText("devFolder");
}

export function npmOrLink(): string {
  return pluginsCoreText("npmOrLink");
}

/** One plugin of the list. */
export type PluginEntry = {
  /** omp's id: `name@marketplace`, or an npm package's name. */
  readonly id: string;
  readonly name: string;
  /** Its marketplace's name, [`devFolder`] or [`npmOrLink`]. */
  readonly from: string;
  readonly description: string | null;
  /** The version installed, else the catalog's (null when it declares none). */
  readonly version: string | null;
  readonly installed: boolean;
  /** Installed and on in omp (a dev folder always is). */
  readonly on: boolean;
  /** Whether omp installs, turns off and removes it: false for a dev folder. */
  readonly managed: boolean;
  /** How Overlord reads it, when it is installed and carries an Overlord block. */
  readonly overlord: PluginView | undefined;
};

function fromOf(plugin: PluginView): string {
  switch (plugin.source.kind) {
    case "marketplace":
      return plugin.source.marketplace;
    case "dev":
      return devFolder();
    default:
      return npmOrLink();
  }
}

/**
 * Every plugin the marketplaces offer, in omp's order, then each installed plugin with an Overlord block no marketplace
 * lists (a dev folder, an npm package, or one whose marketplace omp no longer knows).
 */
export function pluginEntries(
  marketplaces: MarketplacesView | undefined,
  installed: readonly PluginView[],
): PluginEntry[] {
  const listed: PluginEntry[] = (marketplaces?.marketplaces ?? []).flatMap((m) =>
    m.plugins.map((p) => ({
      description: p.description ?? null,
      from: m.name,
      id: p.id,
      installed: p.installed !== null && p.installed !== undefined,
      managed: true,
      name: p.name,
      on: p.installed?.enabled ?? false,
      overlord: installed.find((v) => v.id === p.id),
      version: p.installed?.version ?? p.version ?? null,
    })),
  );
  const ids = new Set(listed.map((e) => e.id));
  const others: PluginEntry[] = installed
    .filter((v) => !ids.has(v.id))
    .map((v) => ({
      description: v.description ?? null,
      from: fromOf(v),
      id: v.id,
      installed: true,
      managed: v.source.kind !== "dev",
      name: v.name,
      on: v.source.kind === "dev" || v.enabled,
      overlord: v,
      version: v.version,
    }));
  return [...listed, ...others];
}

/** The sources the filter offers: each one a shown entry comes from, in the list's order. */
export function pluginSources(entries: readonly PluginEntry[]): string[] {
  return [...new Set(entries.map((e) => e.from))];
}

/**
 * The plugins shown: from `source` ([`ALL_PLUGIN_SOURCES`]: any), whose name, description or source holds every word of
 * `query`, whatever the case.
 */
export function shownPlugins(
  entries: readonly PluginEntry[],
  source: string,
  query: string,
): readonly PluginEntry[] {
  const words = query
    .toLowerCase()
    .split(/\s+/u)
    .filter((w) => w !== "");
  return entries.filter((e) => {
    const text = `${e.name} ${e.description ?? ""} ${e.from}`.toLowerCase();
    return (
      (source === ALL_PLUGIN_SOURCES || e.from === source) && words.every((w) => text.includes(w))
    );
  });
}

/** What turning `entry`'s switch to `on` asks omp: nothing when it already stands so, or omp does not manage it. */
export function switchAction(
  entry: PluginEntry,
  on: boolean,
): "install" | "enable" | "disable" | null {
  if (!entry.managed || entry.on === on) {
    return null;
  }
  if (!on) {
    return "disable";
  }
  return entry.installed ? "enable" : "install";
}

/** Where a plugin stands in words, when Overlord reads more than on or off: its manifest, its contract, its review. */
export function standingOf(entry: PluginEntry): string | null {
  const plugin = entry.overlord;
  if (plugin === undefined) {
    return null;
  }
  if (plugin.state.kind === "invalid") {
    return pluginsCoreText("invalidManifest");
  }
  if (plugin.state.kind === "unsupported") {
    const { major, minor } = plugin.state.contract;
    return pluginsCoreText("needsNewer", { version: `${major}.${minor}` });
  }
  return plugin.grant === "needs_review" ? pluginsCoreText("needsReview") : null;
}

/** What the page says once omp answered an action: the announcer's line, and the line shown under the add form. */
export function outcomeText(outcome: PluginActionOutcome): string {
  switch (outcome.kind) {
    case "marketplace_added":
      return pluginsCoreText("marketplaceAdded", { source: outcome.source });
    case "marketplace_known":
      return pluginsCoreText("marketplaceKnown", { name: outcome.name });
    case "marketplace_refreshed": {
      const changes = [
        outcome.added.length > 0
          ? pluginsCoreText("newList", { names: outcome.added.join(", ") })
          : null,
        outcome.updated.length > 0
          ? pluginsCoreText("newVersionList", { names: outcome.updated.join(", ") })
          : null,
        outcome.removed.length > 0
          ? pluginsCoreText("goneList", { names: outcome.removed.join(", ") })
          : null,
      ].filter((c) => c !== null);
      return changes.length === 0
        ? pluginsCoreText("refreshedNothing", { name: outcome.name })
        : pluginsCoreText("refreshedChanges", { changes: changes.join("; "), name: outcome.name });
    }
    case "installed":
      return pluginsCoreText("installed", { id: outcome.id, version: outcome.version });
    case "enabled":
      return pluginsCoreText("enabled", { id: outcome.id });
    case "disabled":
      return pluginsCoreText("disabled", { id: outcome.id });
    case "upgraded":
      return outcome.from === outcome.to
        ? pluginsCoreText("upgradedAlready", { id: outcome.id, to: outcome.to })
        : pluginsCoreText("upgraded", { from: outcome.from, id: outcome.id, to: outcome.to });
    case "removed":
      return pluginsCoreText("removed", { id: outcome.id });
  }
}

/**
 * The plugins page's state for `project`: the marketplaces' plugins as one list, the actions, and the failure of the last
 * one. `onInstalled` hears each install, for the view to open the consent of a plugin that carries an Overlord block.
 */
export function usePluginsPage(project: string, onInstalled: (id: string) => void) {
  const announce = useContext(Announce);
  const plugins = useQuery(pluginsQuery(project));
  const marketplaces = useQuery(marketplacesQuery());
  const actions = usePluginActions(project);
  const [failure, setFailure] = useState<string | null>(null);
  const run = async (action: () => Promise<PluginActionOutcome | undefined>): Promise<boolean> => {
    setFailure(null);
    try {
      const outcome = await action();
      if (outcome !== undefined) {
        announce(outcomeText(outcome));
        if (outcome.kind === "installed" && outcome.overlord) {
          onInstalled(outcome.id);
        }
      }
      return true;
    } catch (error) {
      setFailure(messageOf(error));
      return false;
    }
  };
  const installed = plugins.data?.plugins ?? [];
  return {
    busy:
      actions.install.isPending ||
      actions.setEnabled.isPending ||
      actions.upgrade.isPending ||
      actions.remove.isPending ||
      actions.setShown.isPending,
    entries:
      plugins.isPending || marketplaces.isPending
        ? undefined
        : pluginEntries(marketplaces.data, installed),
    failure,
    installed,
    marketplaces: marketplaces.data,
    marketplacesError: marketplaces.error === null ? null : messageOf(marketplaces.error),
    pluginsError: plugins.error === null ? null : messageOf(plugins.error),
    remove: (id: string) => run(() => actions.remove.mutateAsync(id)),
    setOn: (entry: PluginEntry, on: boolean) => {
      const action = switchAction(entry, on);
      if (action === "install") {
        void run(() => actions.install.mutateAsync(entry.id));
      } else if (action !== null) {
        void run(() =>
          actions.setEnabled.mutateAsync({ enabled: action === "enable", id: entry.id }),
        );
      }
    },
    setShown: (id: string, shown: boolean) =>
      void run(async () => {
        await actions.setShown.mutateAsync({ id, shown });
        return undefined;
      }),
    upgrade: (id: string) => void run(() => actions.upgrade.mutateAsync(id)),
  };
}
