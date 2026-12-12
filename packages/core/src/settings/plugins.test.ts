import type {
  MarketplacesView,
  PluginActionOutcome,
  PluginView,
} from "@overlord/api/plugins/query";
import { MARKETPLACES_VIEW, REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { describe, expect, it } from "vitest";
import {
  ALL_PLUGIN_SOURCES,
  DEV_FOLDER,
  NPM_OR_LINK,
  outcomeText,
  type PluginEntry,
  pluginEntries,
  pluginSources,
  shownPlugins,
  standingOf,
  switchAction,
} from "./plugins";

const [reference] = REFERENCE_VIEW.plugins as [PluginView];

const ids = (list: readonly PluginEntry[]) => list.map((e) => e.id);

describe("the plugins list", () => {
  it("is every plugin the marketplaces offer, joined to how omp and Overlord read the installed ones", () => {
    const [ref, journal] = pluginEntries(MARKETPLACES_VIEW, [reference]);
    expect(ref).toMatchObject({
      from: "overlord",
      installed: true,
      managed: true,
      on: true,
      version: "1.0.0",
    });
    expect(ref?.overlord).toBe(reference);
    expect(journal).toMatchObject({
      installed: false,
      on: false,
      overlord: undefined,
      version: "1.0.2",
    });
  });

  it("shows the installed version, and the off flag omp keeps, over the catalog's", () => {
    const view: MarketplacesView = {
      marketplaces: [
        {
          name: "acme",
          overlord: false,
          plugins: [
            {
              description: null,
              id: "a@acme",
              installed: { enabled: false, mcp_servers: [], version: "0.9.0" },
              name: "a",
              version: "1.0.0",
            },
          ],
          source: "acme/plugins",
        },
      ],
      offered: null,
    };
    expect(pluginEntries(view, [])[0]).toMatchObject({
      installed: true,
      on: false,
      version: "0.9.0",
    });
  });

  it("adds each installed plugin no marketplace lists: a dev folder always on and not omp's, an npm package", () => {
    const dev = { ...reference, id: "/srv/dev", source: { kind: "dev" } } as PluginView;
    const npm = {
      ...reference,
      enabled: false,
      id: "@scope/p",
      source: { kind: "npm" },
    } as PluginView;
    const entries = pluginEntries({ marketplaces: [], offered: null }, [dev, npm]);
    expect(entries).toMatchObject([
      { from: DEV_FOLDER, managed: false, on: true },
      { from: NPM_OR_LINK, managed: true, on: false },
    ]);
    expect(pluginSources(entries)).toEqual([DEV_FOLDER, NPM_OR_LINK]);
  });

  it("filters by source and by every word of the name, description or source, whatever the case", () => {
    const entries = pluginEntries(MARKETPLACES_VIEW, [reference]);
    expect(ids(shownPlugins(entries, ALL_PLUGIN_SOURCES, "LIVE log"))).toEqual([
      "journal@overlord",
    ]);
    expect(ids(shownPlugins(entries, "overlord", "overlord"))).toEqual(ids(entries));
    expect(shownPlugins(entries, "acme", "")).toEqual([]);
  });
});

describe("a plugin's switch", () => {
  const entry = (over: Partial<PluginEntry>): PluginEntry => ({
    description: null,
    from: "m",
    id: "p@m",
    installed: true,
    managed: true,
    name: "p",
    on: true,
    overlord: undefined,
    version: "1",
    ...over,
  });

  it("installs a plugin omp lacks, turns on one it keeps off, and only turns off one that is on", () => {
    expect(switchAction(entry({ installed: false, on: false }), true)).toBe("install");
    expect(switchAction(entry({ on: false }), true)).toBe("enable");
    expect(switchAction(entry({}), false)).toBe("disable");
    expect(switchAction(entry({}), true)).toBeNull();
  });

  it("asks nothing of omp for a dev folder", () => {
    expect(switchAction(entry({ managed: false }), false)).toBeNull();
  });

  it("names what holds an installed plugin back: its review, its manifest or its contract", () => {
    expect(standingOf(entry({ overlord: { ...reference, grant: "needs_review" } }))).toBe(
      "needs review",
    );
    expect(
      standingOf(
        entry({
          overlord: {
            ...reference,
            state: { contract: { major: 2, minor: 1 }, kind: "unsupported" },
          },
        }),
      ),
    ).toBe("needs a newer Overlord (contract 2.1)");
    expect(standingOf(entry({ overlord: reference }))).toBeNull();
  });
});

describe("what an action's answer says", () => {
  it("says a marketplace omp already had is there, and an upgrade that changed nothing is current", () => {
    expect(
      outcomeText({
        kind: "marketplace_known",
        name: "overlord",
        source: "Les-Sherpas/overlord-plugins",
      }),
    ).toBe("omp already has this marketplace, as overlord.");
    expect(outcomeText({ from: "1.0.0", id: "p@m", kind: "upgraded", to: "1.0.0" })).toBe(
      "p@m is already at 1.0.0.",
    );
  });

  it("says what a refresh changed in the catalog, or that nothing did", () => {
    const refreshed: Extract<PluginActionOutcome, { kind: "marketplace_refreshed" }> = {
      added: [],
      kind: "marketplace_refreshed",
      name: "skills",
      removed: [],
      updated: [],
    };
    expect(outcomeText(refreshed)).toBe("Refreshed skills: nothing changed.");
    expect(
      outcomeText({ ...refreshed, added: ["tools", "docs"], removed: ["old"], updated: ["core"] }),
    ).toBe("Refreshed skills; new: tools, docs; new version: core; gone: old.");
  });
});
