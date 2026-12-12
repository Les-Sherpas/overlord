import type { MarketplacesView, PluginsView } from "../plugins/query";
import type { Routes } from "./fakeOverlordd";

/** The reference plugin as overlordd lists it: one resident screen, a manifest that is ok. */
export const REFERENCE_VIEW: PluginsView = {
  overlord_version: "10.1.0",
  plugins_enabled: true,
  plugins: [
    {
      components: { mcp_servers: [], skills: [] },
      description: "Shows the plugin contract at work.",
      enabled: true,
      grant: "granted",
      grant_key: "key-reference",
      id: "reference@overlord",
      name: "reference",
      permissions: [],
      shown: true,
      source: { kind: "marketplace", marketplace: "overlord" },
      screens: [
        {
          fill: false,
          icon: "puzzle",
          id: "hello",
          order: 100,
          placement: "resident",
          title: "Reference",
        },
      ],
      settings: [],
      state: { kind: "ok" },
      version: "1.0.0",
    },
  ],
};

/** omp's marketplaces as overlordd lists them: Overlord's, which offers `REFERENCE_VIEW`'s plugin (installed) and one more. */
export const MARKETPLACES_VIEW: MarketplacesView = {
  marketplaces: [
    {
      name: "overlord",
      overlord: true,
      plugins: [
        {
          description: "Shows the plugin contract at work.",
          id: "reference@overlord",
          installed: { enabled: true, mcp_servers: [], version: "1.0.0" },
          name: "reference",
          version: "1.0.0",
        },
        {
          description: "The main session's activity as a live log.",
          id: "journal@overlord",
          installed: null,
          name: "journal",
          version: "1.0.2",
        },
      ],
      source: "Les-Sherpas/overlord-plugins",
      takes_token: true,
      token: null,
    },
  ],
  offered: null,
};

/** The frame `POST /api/plugins/{id}/frame` hands back: the capability path and its load token. */
export const REFERENCE_SRC = "/plugins/v/cap/index.html?plugin_load_token=tok-reference";

/** `REFERENCE_VIEW`'s plugin as a probe that asks to read sessions and links, with an omp skill and MCP server, awaiting review. */
export const REVIEW_VIEW: PluginsView = {
  ...REFERENCE_VIEW,
  plugins: REFERENCE_VIEW.plugins.map((plugin) => ({
    ...plugin,
    components: {
      mcp_servers: [
        { args: ["-y", "@scope/docs"], command: "npx", name: "docs", transport: "stdio" },
      ],
      skills: ["review"],
    },
    grant: "needs_review",
    grant_key: "key-new",
    permissions: [{ kind: "sessions.read" }, { kind: "links", origins: ["https://github.com"] }],
  })),
};

/**
 * The plugin routes, for a test of `serve`: the list as `view`, every frame as `src`, and an allow that accepts the
 * view's current `grant_key` of the plugin and refuses any other with the 409 overlordd answers.
 */
export function pluginRoutes(view: PluginsView = REFERENCE_VIEW, src = REFERENCE_SRC): Routes {
  return {
    "GET /api/plugins": () => view,
    "POST /api/plugins/:id/allow": ({ body, params }) => {
      const plugin = view.plugins.find((candidate) => candidate.id === params["id"]);
      const key = (body as { grant_key?: string } | undefined)?.grant_key;
      return plugin !== undefined && plugin.grant_key === key
        ? { ...plugin, grant: "granted" }
        : Response.json({ error: "the plugin changed since it was shown" }, { status: 409 });
    },
    "POST /api/plugins/:id/frame": () => ({ src }),
  };
}
