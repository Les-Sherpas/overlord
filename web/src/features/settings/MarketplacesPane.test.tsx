import type { SettingRow, Settings, Skill } from "@overlord/api/client/types.gen";
import type { MarketplacesView, PluginActionOutcome } from "@overlord/api/plugins/query";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { MARKETPLACES_VIEW } from "@overlord/api/testing/plugins";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { MarketplacesPane } from "./MarketplacesPane";

const PROJECT = "/test/workspace";

const SKILLS: Skill[] = [
  { description: "", enabled: true, name: "triage", source: "overlord" },
  { description: "", enabled: true, name: "reply", source: "~/.agents/skills" },
];

function renderPane(
  marketplaces: MarketplacesView = MARKETPLACES_VIEW,
  extra: Parameters<typeof serve>[0] = {},
): Call[] {
  const calls = serve({
    "GET /api/plugins/marketplaces": () => marketplaces,
    "GET /api/settings": () => ({ ...STORY_SETTINGS, rows: [] }),
    "GET /api/skills": () => ({ skills: SKILLS }),
    ...extra,
  });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <MarketplacesPane project={PROJECT} />
    </QueryClientProvider>,
  );
  return calls;
}

const posted = (calls: readonly Call[], suffix: string) =>
  calls.find((c) => c.method === "POST" && c.path.endsWith(suffix));

afterEach(() => cleanup());

describe("Settings → Integrations → Marketplaces", () => {
  it("lists each marketplace omp knows with what it provides, Overlord's marked and not offered again", async () => {
    renderPane({
      ...MARKETPLACES_VIEW,
      marketplaces: MARKETPLACES_VIEW.marketplaces.map((m) => ({
        ...m,
        plugins: m.plugins.map((p) =>
          p.installed ? { ...p, installed: { ...p.installed, mcp_servers: ["docs"] } } : p,
        ),
      })),
    });
    const list = await screen.findByRole("list", { name: "Marketplaces" });
    const row = within(list).getByText("overlord").closest("li") as HTMLElement;
    expect(within(row).getByText("Overlord's plugins")).toBeTruthy();
    expect(within(row).getByText("Les-Sherpas/overlord-plugins")).toBeTruthy();
    expect(
      await within(row).findByText("2 plugins, 1 installed · 1 skill · 1 MCP server (docs)"),
    ).toBeTruthy();
    expect(within(list).queryByRole("button", { name: "Add" })).toBeNull();
  });

  it("says there is no marketplace yet when omp has none and none is offered", async () => {
    renderPane({ marketplaces: [], offered: null });
    expect(await screen.findByText("No marketplace yet: add one below.")).toBeTruthy();
    expect(screen.getByRole("textbox", { name: "Marketplace to add" })).toBeTruthy();
  });

  it("offers Overlord's marketplace while omp has none from its source, and adds it through omp", async () => {
    const calls = renderPane(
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
    renderPane(MARKETPLACES_VIEW, {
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
    expect(
      screen.getByRole<HTMLInputElement>("textbox", { name: "Marketplace to add" }).value,
    ).toBe("");
  });

  it("keeps the next source typed while an add is in flight", async () => {
    let acknowledge!: (outcome: PluginActionOutcome) => void;
    const pending = new Promise<PluginActionOutcome>((resolve) => {
      acknowledge = resolve;
    });
    const calls = renderPane(MARKETPLACES_VIEW, {
      "POST /api/plugins/marketplaces": () => pending,
    });
    const source = await screen.findByRole<HTMLInputElement>("textbox", {
      name: "Marketplace to add",
    });
    const add = screen.getByRole<HTMLButtonElement>("button", { name: "Add marketplace" });
    await userEvent.type(source, "acme/first");
    await userEvent.click(add);
    await waitFor(() =>
      expect(posted(calls, "/marketplaces")?.body).toEqual({ source: "acme/first" }),
    );
    await userEvent.clear(source);
    await userEvent.type(source, "acme/next");
    acknowledge({ kind: "marketplace_added", name: "first", source: "acme/first" });

    expect(await screen.findByText("Added the marketplace acme/first.")).toBeTruthy();
    expect(source.value).toBe("acme/next");
    expect(add.disabled).toBe(false);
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
    section: "Security",
    set: [],
    source: "s",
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

describe("Settings → Integrations → Marketplaces' tokens", () => {
  it("offers the stored secrets by scope, name and last 4 characters, and names the chosen one", async () => {
    const calls = renderPane(MARKETPLACES_VIEW, {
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
    const calls = renderPane(named, {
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
    const calls = renderPane(local, {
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
    renderPane(MARKETPLACES_VIEW, {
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
    const calls = renderPane(MARKETPLACES_VIEW, {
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
