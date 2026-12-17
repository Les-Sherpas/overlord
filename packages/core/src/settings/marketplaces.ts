/**
 * Settings → Integrations, where the marketplaces are: omp's marketplaces, each with its token, its refresh and what it provides (its catalog's
 * plugins, and the skills and MCP servers its installed plugins bring), Overlord's own offered while omp has none from
 * its source, and the add form. Settings → Skills and Settings → Plugins only link here.
 */
import type { Skill } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  type MarketplaceView,
  marketplacesQuery,
  type PluginActionOutcome,
  type TokenSecret,
  usePluginActions,
} from "@overlord/api/plugins/query";
import { skillsQuery } from "@overlord/api/settings/skills";
import { useQuery } from "@tanstack/react-query";
import { useContext, useState } from "react";
import { Announce } from "./announce";
import { marketplacesCoreText } from "./marketplaces.i18n";
import { outcomeText } from "./plugins";

/** The section id of Settings → Integrations, where the marketplaces are, as the page's URL names it. */
export const MARKETPLACES_SECTION = "integrations";

/**
 * What marketplace `m` provides, in words: its plugins and how many omp installed, the skills omp loads from it (when
 * `skills` is read and holds one), and the MCP servers its installed plugins bring, by name: those of plugins turned on,
 * then, apart and said off, those only plugins turned off bring, which no session starts.
 */
export function marketplaceProvides(
  m: MarketplaceView,
  skills: readonly Skill[] | undefined,
): string {
  const installed = m.plugins.flatMap((p) => (p.installed ? [p.installed] : []));
  const said = [
    m.plugins.length === 0
      ? marketplacesCoreText("noPlugin")
      : marketplacesCoreText(installed.length === 0 ? "pluginsNoneInstalled" : "pluginsInstalled", {
          installed: installed.length,
          n: m.plugins.length,
        }),
  ];
  const fromHere = (skills ?? []).filter((s) => s.source === m.name).length;
  if (fromHere > 0) {
    said.push(marketplacesCoreText("skills", { n: fromHere }));
  }
  const on = new Set(installed.filter((p) => p.enabled).flatMap((p) => p.mcp_servers));
  const off = new Set(
    installed.flatMap((p) => (p.enabled ? [] : p.mcp_servers)).filter((s) => !on.has(s)),
  );
  const servers = (names: ReadonlySet<string>, state: string) =>
    marketplacesCoreText("mcpServers", {
      n: names.size,
      names: [...names].sort().join(", "),
      state,
    });
  if (on.size > 0) {
    said.push(servers(on, ""));
  }
  if (off.size > 0) {
    said.push(servers(off, marketplacesCoreText("mcpServersOff")));
  }
  return said.join(" · ");
}

/** The line Skills and Plugins show above their list, before the link to Settings → Integrations, where the marketplaces are. */
export function fromMarketplaces(count: number): string {
  return count === 0
    ? marketplacesCoreText("fromNone")
    : marketplacesCoreText("fromCount", { n: count });
}

/** How many of `marketplaces` the skills omp loads come from. */
export function skillMarketplaceCount(
  skills: readonly Skill[],
  marketplaces: readonly MarketplaceView[],
): number {
  const sources = new Set(skills.map((s) => s.source));
  return marketplaces.filter((m) => sources.has(m.name)).length;
}

/** {@link skillMarketplaceCount} of `skills` over omp's marketplaces; undefined until both are read. */
export function useSkillMarketplaceCount(skills: readonly Skill[] | undefined): number | undefined {
  const marketplaces = useQuery(marketplacesQuery());
  return skills === undefined || marketplaces.data === undefined
    ? undefined
    : skillMarketplaceCount(skills, marketplaces.data.marketplaces);
}

/**
 * The marketplaces page's state: the marketplaces and the skills, the actions (add, token, refresh), and the failure or
 * the answer of the last one, which the announcer also says.
 */
export function useMarketplacesPage(project: string) {
  const announce = useContext(Announce);
  const marketplaces = useQuery(marketplacesQuery());
  const skills = useQuery(skillsQuery());
  const actions = usePluginActions(project);
  const [failure, setFailure] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const run = async (action: () => Promise<PluginActionOutcome | undefined>): Promise<boolean> => {
    setFailure(null);
    setNotice(null);
    try {
      const outcome = await action();
      if (outcome !== undefined) {
        announce(outcomeText(outcome));
        setNotice(outcomeText(outcome));
      }
      return true;
    } catch (error) {
      setFailure(messageOf(error));
      return false;
    }
  };
  return {
    /** Adds `source`, git given `token`'s value for a private repository; the marketplace keeps that token. */
    add: (source: string, token: TokenSecret | null) =>
      run(() => actions.addMarketplace.mutateAsync({ source, token })),
    busy:
      actions.addMarketplace.isPending ||
      actions.setMarketplaceToken.isPending ||
      actions.refreshMarketplace.isPending,
    failure,
    marketplaces: marketplaces.data,
    /** The answer of the last add or refresh. */
    notice,
    readError: marketplaces.error === null ? null : messageOf(marketplaces.error),
    /** Clones marketplace `name` again, with its token: new plugins and versions then show. */
    refresh: (name: string) => void run(() => actions.refreshMarketplace.mutateAsync(name)),
    /** Marketplace `name` takes its token from `token` from now on; null: none. */
    setToken: (name: string, token: TokenSecret | null) =>
      void run(async () => {
        await actions.setMarketplaceToken.mutateAsync({ name, token });
        return undefined;
      }),
    skills: skills.data?.skills,
  };
}
