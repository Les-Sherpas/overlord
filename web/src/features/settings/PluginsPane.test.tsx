import type { SettingRow, Settings } from "@overlord/api/client/types.gen";
import type { MarketplacesView, PluginsView } from "@overlord/api/plugins/query";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { MARKETPLACES_VIEW, REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { PluginsPane } from "./PluginsPane";

const PROJECT = "/test/workspace";

function renderPane(
  view: PluginsView,
  marketplaces: MarketplacesView = MARKETPLACES_VIEW,
  extra: Parameters<typeof serve>[0] = {},
): Call[] {
  const calls = serve({
    "GET /api/plugins": () => view,
    "GET /api/plugins/marketplaces": () => marketplaces,
    "GET /api/settings": () => ({ ...STORY_SETTINGS, rows: [] }),
    ...extra,
  });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <PluginsPane project={PROJECT} />
    </QueryClientProvider>,
  );
  return calls;
}

async function pluginRow(name: string): Promise<HTMLElement> {
  const list = await screen.findByRole("list", { name: "Plugins" });
  return within(list).getByText(name).closest("li") as HTMLElement;
}

const posted = (calls: readonly Call[], suffix: string) =>
  calls.find((c) => c.method === "POST" && c.path.endsWith(suffix));

afterEach(() => cleanup());

describe("Settings → Plugins' marketplaces", () => {
  it("lists each marketplace omp knows, Overlord's marked as such and not offered again", async () => {
    renderPane(REFERENCE_VIEW);
    const list = await screen.findByRole("list", { name: "Marketplaces" });
    const row = within(list).getByText("overlord").closest("li") as HTMLElement;
    expect(within(row).getByText("Overlord's plugins")).toBeTruthy();
    expect(within(row).getByText("Les-Sherpas/overlord-plugins")).toBeTruthy();
    expect(within(row).getByText("2 plugins")).toBeTruthy();
    expect(within(list).queryByRole("button", { name: "Add" })).toBeNull();
  });

  it("offers Overlord's marketplace while omp has none from its source, and adds it through omp", async () => {
    const calls = renderPane(
      REFERENCE_VIEW,
      { marketplaces: [], offered: "acme/plugins" },
      {
        "POST /api/plugins/marketplaces": () => ({
          kind: "marketplace_added",
          name: "plugins",
          source: "acme/plugins",
        }),
      },
    );
    const list = await screen.findByRole("list", { name: "Marketplaces" });
    expect(within(list).getByText(/acme\/plugins · not added/u)).toBeTruthy();
    await userEvent.click(within(list).getByRole("button", { name: "Add" }));
    await waitFor(() =>
      expect(posted(calls, "/marketplaces")?.body).toEqual({ source: "acme/plugins" }),
    );
    expect(await screen.findByText("Added the marketplace acme/plugins.")).toBeTruthy();
  });

  it("says a marketplace omp already has is there, as no failure", async () => {
    renderPane(REFERENCE_VIEW, MARKETPLACES_VIEW, {
      "POST /api/plugins/marketplaces": () => ({
        kind: "marketplace_known",
        name: "overlord",
        source: "Les-Sherpas/overlord-plugins",
      }),
    });
    await userEvent.type(
      await screen.findByRole("textbox", { name: "Marketplace to add" }),
      "https://github.com/Les-Sherpas/overlord-plugins",
    );
    await userEvent.click(screen.getByRole("button", { name: "Add marketplace" }));
    expect(await screen.findByText("omp already has this marketplace, as overlord.")).toBeTruthy();
    expect(screen.queryByText("Not done")).toBeNull();
  });
});

/** Settings rows with two stored secrets and one referenced but unset: what the token select offers. */
function secretsSettings(): Settings {
  const secret = (
    scope: "perso" | "work",
    name: string,
    stored: boolean,
    hint: string | null,
  ): SettingRow => ({
    applies: "live" as const,
    changed: false,
    control: { k: "secret" as const },
    id: `secret.${scope}.${name}`,
    label: name,
    note: "",
    sealed: {
      hint,
      lastReadTs: null,
      refs: true,
      rotatedBy: null,
      rotatedTs: null,
      scope,
      scopeWide: [],
      setTs: stored ? 1 : null,
      stored,
      usedBy: [],
    },
    section: "Secrets",
    set: [],
    source: "s",
    tab: "security" as const,
    value: null,
    visible: true,
  });
  return {
    ...STORY_SETTINGS,
    rows: [
      secret("perso", "GH_MARKETPLACE_TOKEN", true, "1234"),
      secret("work", "WORK_TOKEN", true, null),
      secret("perso", "NEVER_SET", false, null),
    ],
  };
}

describe("Settings → Plugins' marketplace tokens", () => {
  it("offers the stored secrets by scope, name and last 4 characters, and names the chosen one", async () => {
    const calls = renderPane(REFERENCE_VIEW, MARKETPLACES_VIEW, {
      "GET /api/settings": () => secretsSettings(),
      "PUT /api/plugins/marketplaces/overlord/token": () => ({
        marketplace: "overlord",
        token: { hint: "1234", name: "GH_MARKETPLACE_TOKEN", scope: "perso", stored: true },
      }),
    });
    const list = await screen.findByRole("list", { name: "Marketplaces" });
    await userEvent.click(within(list).getByRole("combobox", { name: "Token of overlord" }));
    expect(await screen.findByRole("option", { name: "Work · WORK_TOKEN" })).toBeTruthy();
    expect(screen.queryByRole("option", { name: /NEVER_SET/u })).toBeNull();
    await userEvent.click(
      screen.getByRole("option", { name: "Personal · GH_MARKETPLACE_TOKEN · …1234" }),
    );
    await waitFor(() =>
      expect(
        calls.find((c) => c.method === "PUT" && c.path.endsWith("/marketplaces/overlord/token"))
          ?.body,
      ).toEqual({ token: { name: "GH_MARKETPLACE_TOKEN", scope: "perso" } }),
    );
  });

  it("shows the secret a marketplace names, set or not, and clears it with No token", async () => {
    const named: MarketplacesView = {
      ...MARKETPLACES_VIEW,
      marketplaces: MARKETPLACES_VIEW.marketplaces.map((m) => ({
        ...m,
        token: { hint: null, name: "GONE", scope: "work", stored: false },
      })),
    };
    const calls = renderPane(REFERENCE_VIEW, named, {
      "GET /api/settings": () => secretsSettings(),
      "PUT /api/plugins/marketplaces/overlord/token": () => ({
        marketplace: "overlord",
        token: null,
      }),
    });
    const list = await screen.findByRole("list", { name: "Marketplaces" });
    const select = within(list).getByRole("combobox", { name: "Token of overlord" });
    await waitFor(() => expect(within(select).getByText("Work · GONE · not set")).toBeTruthy());
    await userEvent.click(select);
    await userEvent.click(await screen.findByRole("option", { name: "No token" }));
    await waitFor(() =>
      expect(
        calls.find((c) => c.method === "PUT" && c.path.endsWith("/marketplaces/overlord/token"))
          ?.body,
      ).toEqual({ token: null }),
    );
  });

  it("draws no token for a marketplace git cannot send one to, and still refreshes it", async () => {
    const local: MarketplacesView = {
      ...MARKETPLACES_VIEW,
      marketplaces: MARKETPLACES_VIEW.marketplaces.map((m) => ({
        ...m,
        source: "/srv/marketplace",
        takes_token: false,
      })),
    };
    const calls = renderPane(REFERENCE_VIEW, local, {
      "POST /api/plugins/marketplaces/overlord/refresh": () => ({
        added: ["decisions"],
        kind: "marketplace_refreshed",
        name: "overlord",
        removed: [],
        updated: [],
      }),
    });
    const list = await screen.findByRole("list", { name: "Marketplaces" });
    expect(within(list).queryByRole("combobox", { name: "Token of overlord" })).toBeNull();
    await userEvent.click(within(list).getByRole("button", { name: "Refresh" }));
    await waitFor(() => expect(posted(calls, "/marketplaces/overlord/refresh")).toBeTruthy());
  });

  it("shows a refused refresh in git's words, as overlordd masked them", async () => {
    renderPane(REFERENCE_VIEW, MARKETPLACES_VIEW, {
      "POST /api/plugins/marketplaces/overlord/refresh": () =>
        Response.json(
          {
            error:
              "omp plugin marketplace update overlord --json failed: fatal: Authentication failed. `overlord` has no token: if its repository is private, pick the secret holding a token that can read it (MARKETPLACE_SOURCE_UNAVAILABLE)",
          },
          { status: 409 },
        ),
    });
    const list = await screen.findByRole("list", { name: "Marketplaces" });
    await userEvent.click(within(list).getByRole("button", { name: "Refresh" }));
    expect(await screen.findByText(/`overlord` has no token/u)).toBeTruthy();
    expect(screen.getByText("Not done")).toBeTruthy();
  });

  it("adds a marketplace with the token chosen in the form", async () => {
    const calls = renderPane(REFERENCE_VIEW, MARKETPLACES_VIEW, {
      "GET /api/settings": () => secretsSettings(),
      "POST /api/plugins/marketplaces": () => ({
        kind: "marketplace_added",
        name: "agent-skills",
        source: "Les-Sherpas/agent-skills",
      }),
    });
    await userEvent.type(
      await screen.findByRole("textbox", { name: "Marketplace to add" }),
      "Les-Sherpas/agent-skills",
    );
    await userEvent.click(
      screen.getByRole("combobox", { name: "Token for the marketplace to add" }),
    );
    await userEvent.click(await screen.findByRole("option", { name: "Work · WORK_TOKEN" }));
    await userEvent.click(screen.getByRole("button", { name: "Add marketplace" }));
    await waitFor(() =>
      expect(posted(calls, "/marketplaces")?.body).toEqual({
        source: "Les-Sherpas/agent-skills",
        token: { name: "WORK_TOKEN", scope: "work" },
      }),
    );
  });
});

describe("Settings → Plugins' plugins", () => {
  it("lists every plugin the marketplaces offer, installed or not, with its source", async () => {
    renderPane(REFERENCE_VIEW);
    const reference = await pluginRow("reference");
    expect(
      within(reference).getByRole("switch", { name: "reference on" }).getAttribute("aria-checked"),
    ).toBe("true");
    const journal = await pluginRow("journal");
    expect(within(journal).getByText("1.0.2")).toBeTruthy();
    expect(within(journal).getByText("overlord")).toBeTruthy();
    expect(
      within(journal).getByRole("switch", { name: "journal on" }).getAttribute("aria-checked"),
    ).toBe("false");
    expect(within(journal).queryByRole("button", { name: "Remove journal" })).toBeNull();
    expect(screen.queryByPlaceholderText("name@marketplace")).toBeNull();
  });

  it("installs a plugin omp lacks when its switch turns on", async () => {
    const calls = renderPane(REFERENCE_VIEW, MARKETPLACES_VIEW, {
      "POST /api/plugins/install": () => ({
        id: "journal@overlord",
        kind: "installed",
        overlord: false,
        version: "1.0.2",
      }),
    });
    await userEvent.click(
      within(await pluginRow("journal")).getByRole("switch", { name: "journal on" }),
    );
    await waitFor(() =>
      expect(posted(calls, "/install")?.body).toEqual({ id: "journal@overlord" }),
    );
  });

  it("turns an installed plugin off through omp, keeping it installed", async () => {
    const calls = renderPane(REFERENCE_VIEW, MARKETPLACES_VIEW, {
      "POST /api/plugins/:id/enabled": () => ({ id: "reference@overlord", kind: "disabled" }),
    });
    await userEvent.click(
      within(await pluginRow("reference")).getByRole("switch", { name: "reference on" }),
    );
    await waitFor(() => expect(posted(calls, "/enabled")?.body).toEqual({ enabled: false }));
    expect(calls.some((c) => c.method === "DELETE")).toBe(false);
  });

  it("hides a plugin's screens here from its menu", async () => {
    const calls = renderPane(REFERENCE_VIEW, MARKETPLACES_VIEW, {
      "POST /api/plugins/:id/shown": () => ({ id: "reference@overlord", shown: false }),
    });
    within(await pluginRow("reference"))
      .getByRole("button", { name: "More actions for reference" })
      .focus();
    await userEvent.keyboard("{Enter}");
    const hide = await screen.findByRole("menuitem", { name: "Hide here" });
    await waitFor(() => expect(document.activeElement).toBe(hide));
    await userEvent.keyboard("{Enter}");
    await waitFor(() => expect(posted(calls, "/shown")?.body).toEqual({ shown: false }));
    expect(posted(calls, "/shown")?.query).toEqual({ project: PROJECT });
  });

  it("lists a dev folder no marketplace offers, always on, with nothing to remove", async () => {
    renderPane(
      {
        ...REFERENCE_VIEW,
        plugins: REFERENCE_VIEW.plugins.map((plugin) => ({
          ...plugin,
          id: "/home/me/plugin",
          source: { kind: "dev" },
        })),
      },
      { marketplaces: [], offered: null },
    );
    const row = await pluginRow("reference");
    expect(within(row).getByText("dev folder")).toBeTruthy();
    const on = within(row).getByRole("switch", { name: "reference on" });
    expect(on.getAttribute("aria-checked")).toBe("true");
    expect(on.hasAttribute("data-disabled")).toBe(true);
    expect(within(row).queryByRole("button", { name: "Remove reference" })).toBeNull();
  });

  it("filters by words over the name, description and source", async () => {
    renderPane(REFERENCE_VIEW);
    await pluginRow("journal");
    await userEvent.type(screen.getByRole("searchbox", { name: "Filter plugins" }), "live log");
    const list = screen.getByRole("list", { name: "Plugins" });
    expect(within(list).queryByText("reference")).toBeNull();
    expect(within(list).getByText("journal")).toBeTruthy();
  });

  it("says why an install was refused, in overlord's words", async () => {
    renderPane(REFERENCE_VIEW, MARKETPLACES_VIEW, {
      "POST /api/plugins/install": () =>
        Response.json(
          { error: "omp plugin install journal@overlord --json: no such plugin" },
          { status: 409 },
        ),
    });
    await userEvent.click(
      within(await pluginRow("journal")).getByRole("switch", { name: "journal on" }),
    );
    expect(await screen.findByText(/no such plugin/u)).toBeTruthy();
  });
});
