import type { MarketplacesView, PluginsView } from "@overlord/api/plugins/query";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { MARKETPLACES_VIEW, REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PluginsPane } from "./PluginsPane";

const onSection = vi.fn<(id: string) => void>();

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
      <PluginsPane onSection={onSection} project={PROJECT} />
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
  it("lists no marketplace, and links to Marketplaces with how many the plugins come from", async () => {
    renderPane(REFERENCE_VIEW);
    await pluginRow("reference");
    expect(screen.queryByRole("list", { name: "Marketplaces" })).toBeNull();
    expect(screen.queryByRole("textbox", { name: "Marketplace to add" })).toBeNull();
    expect(screen.getByText("From 1 marketplace")).toBeTruthy();
    onSection.mockClear();
    await userEvent.click(screen.getByRole("button", { name: "Manage marketplaces" }));
    expect(onSection).toHaveBeenCalledWith("marketplaces");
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
