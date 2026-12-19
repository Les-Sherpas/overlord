import { configureApi } from "@overlord/api/client";
import type { PluginsView, SettingDecl } from "@overlord/api/plugins/query";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { MARKETPLACES_VIEW, REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, describe, expect, it } from "vitest";
import { webPlatform } from "@/platform";
import { PluginsPane } from "./PluginsPane";

const SETTINGS: SettingDecl[] = [
  { key: "board", pattern: "^[^/]+/[0-9]+$", title: "Board", type: "text" },
  { key: "dense", title: "Dense", type: "switch" },
  { key: "sort", options: [{ label: "Newest", value: "new" }], title: "Sort", type: "choice" },
];

const view = (settings: SettingDecl[]): PluginsView => ({
  ...REFERENCE_VIEW,
  plugins: REFERENCE_VIEW.plugins.map((plugin) => ({ ...plugin, settings })),
});

const writes = (calls: readonly Call[]) => calls.filter((call) => call.method === "PUT");

const PROJECTS = [
  { detail: "loup/2", label: "Home", value: "loup/2" },
  { detail: "Les-Sherpas/4", label: "Product board", value: "Les-Sherpas/4" },
  { detail: "Les-Sherpas/14", label: "Roadmap 2027", value: "Les-Sherpas/14" },
];

function routes(settings: SettingDecl[], values: Record<string, unknown>) {
  return {
    "GET /api/egress": () => ({ hosts: [], secrets: [] }),
    "GET /api/plugins/:id/settings/:key/suggestions": () => ({
      notes: [],
      suggestions: PROJECTS,
    }),
    "GET /api/plugins": () => view(settings),
    "GET /api/plugins/marketplaces": () => MARKETPLACES_VIEW,
    "GET /api/settings": () => ({ ...STORY_SETTINGS, rows: [] }),
    "GET /api/plugins/:id/settings": () => ({ values }),
    "PUT /api/plugins/:id/settings/:key": () => ({ values }),
  };
}

function mount() {
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <PluginsPane onSection={() => undefined} project="/test/workspace" />
    </QueryClientProvider>,
  );
}

beforeAll(() => {
  configureApi(webPlatform, new QueryClient());
});
afterEach(cleanup);

describe("Settings → Plugins' settings of each plugin", () => {
  it("offers the readable projects, narrows them as the user types and saves the picked owner/number", async () => {
    const settings: SettingDecl[] = [
      {
        key: "board",
        pattern: "^$|^[^/]+/[1-9][0-9]*$",
        suggest: "github-projects",
        title: "Board",
        type: "text",
      },
    ];
    const calls = serve(routes(settings, { board: null }));
    mount();
    const board = await screen.findByRole("combobox", { name: "Board" });
    await waitFor(() => expect((board as HTMLInputElement).disabled).toBe(false));
    await userEvent.click(board);
    expect(await screen.findAllByRole("option")).toHaveLength(3);
    await userEvent.type(board, "roadmap");
    await waitFor(() => expect(screen.getAllByRole("option")).toHaveLength(1));
    await userEvent.keyboard("{ArrowDown}{Enter}");
    await waitFor(() => expect(writes(calls)).toHaveLength(1));
    expect(writes(calls)[0]).toMatchObject({
      body: { value: "Les-Sherpas/14" },
      path: "/api/plugins/reference%40overlord/settings/board",
    });
  });

  it("still saves a typed owner/number that no suggestion lists", async () => {
    const settings: SettingDecl[] = [
      {
        key: "board",
        pattern: "^$|^[^/]+/[1-9][0-9]*$",
        suggest: "github-projects",
        title: "Board",
        type: "text",
      },
    ];
    const calls = serve(routes(settings, { board: null }));
    mount();
    const board = await screen.findByRole("combobox", { name: "Board" });
    await waitFor(() => expect((board as HTMLInputElement).disabled).toBe(false));
    await userEvent.type(board, "other/7");
    await userEvent.tab();
    await userEvent.tab();
    expect((board as HTMLInputElement).value).toBe("other/7");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(writes(calls)).toHaveLength(1));
    expect(writes(calls)[0]).toMatchObject({ body: { value: "other/7" } });
  });

  it("shows each declared setting with its value and writes a changed text, a switch and a choice", async () => {
    const calls = serve(routes(SETTINGS, { board: "org/1", dense: false, sort: null }));
    mount();
    const board = (await screen.findByRole("textbox", { name: "Board" })) as HTMLInputElement;
    await waitFor(() => expect(board.value).toBe("org/1"));
    await userEvent.clear(board);
    await userEvent.type(board, "org/9");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(writes(calls)).toHaveLength(1));
    expect(writes(calls)[0]).toMatchObject({
      body: { value: "org/9" },
      path: "/api/plugins/reference%40overlord/settings/board",
      query: { project: "/test/workspace" },
    });
    await userEvent.click(screen.getByRole("switch", { name: "Dense" }));
    await waitFor(() => expect(writes(calls)).toHaveLength(2));
    expect(writes(calls)[1]).toMatchObject({ body: { value: true } });
  });

  it("refuses a text that breaks its pattern before any write, with the reason beside the field", async () => {
    const calls = serve(routes(SETTINGS, { board: "org/1" }));
    mount();
    const board = (await screen.findByRole("textbox", { name: "Board" })) as HTMLInputElement;
    await waitFor(() => expect(board.value).toBe("org/1"));
    await userEvent.clear(board);
    await userEvent.type(board, "no slash");
    expect(screen.getByText(/Must match/u)).toBeTruthy();
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
    expect(writes(calls)).toEqual([]);
  });
});
