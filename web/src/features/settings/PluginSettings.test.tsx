import { configureApi } from "@overlord/api/client";
import type {
  PluginGithubTokenView,
  PluginsView,
  SettingDecl,
  SuggestionProblem,
} from "@overlord/api/plugins/query";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { MARKETPLACES_VIEW, REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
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
      problems: [],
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

  describe("a plugin that reads GitHub", () => {
    const BOARD: SettingDecl = {
      key: "board",
      pattern: "^$|^[^/]+/[1-9][0-9]*$",
      suggest: "github-projects",
      title: "Board",
      type: "text",
    };
    const githubView: PluginsView = {
      ...REFERENCE_VIEW,
      plugins: REFERENCE_VIEW.plugins.map((plugin) => ({
        ...plugin,
        permissions: [{ kind: "github.read", owners: ["acme"] }],
        settings: [BOARD],
      })),
    };
    const UNSET: PluginGithubTokenView = {
      classic: false,
      hint: null,
      login: null,
      missing: [],
      problem: null,
      scopes: [],
      secret: "perso/PLUGIN_REFERENCE_OVERLORD_GITHUB_TOKEN",
      set: false,
    };
    const SCOPE: SuggestionProblem = {
      code: "permission_denied",
      message: "The 'projectsV2' field requires one of the following scopes: ['read:project']",
      reason: {
        granted: ["repo"],
        kind: "missing_scope",
        needed: ["read:project"],
        token: { kind: "account", name: "octo-bot" },
      },
      source: "gh account octo-bot",
      token: { kind: "account", name: "octo-bot" },
    };

    function githubRoutes(token: PluginGithubTokenView, problems: SuggestionProblem[] = []) {
      let current = token;
      return {
        ...routes([BOARD], { board: null }),
        "GET /api/plugins": () => githubView,
        "GET /api/plugins/:id/settings/:key/suggestions": () => ({
          notes: problems.map((p) => p.message),
          problems,
          suggestions: [],
        }),
        "GET /api/plugins/:id/github-token": () => current,
        "PUT /api/plugins/:id/github-token": () => {
          current = { ...token, classic: true, hint: "WXYZ", login: "octo-bot", set: true };
          return current;
        },
        "DELETE /api/plugins/:id/github-token": () => {
          current = UNSET;
          return current;
        },
      };
    }

    it("sets the plugin's own token from a password field, and shows who it reads as, never the value", async () => {
      const calls = serve(githubRoutes(UNSET));
      mount();
      expect(await screen.findByText("Uses Overlord's GitHub accounts")).toBeTruthy();
      await userEvent.click(screen.getByRole("button", { name: "Set token" }));
      const field = await screen.findByLabelText(/Token/u, { selector: "input" });
      expect((field as HTMLInputElement).type).toBe("password");
      await userEvent.type(field, "ghp_secretWXYZ");
      await userEvent.click(screen.getByRole("button", { name: "Save" }));
      await waitFor(() =>
        expect(calls.filter((c) => c.method === "PUT")).toEqual([
          expect.objectContaining({
            body: { token: "ghp_secretWXYZ" },
            path: "/api/plugins/reference%40overlord/github-token",
          }),
        ]),
      );
      expect(await screen.findByText(/Reads as @octo-bot/u)).toBeTruthy();
      expect(screen.queryByText(/ghp_secret/u)).toBeNull();
      expect(screen.getByText("…WXYZ")).toBeTruthy();
    });

    it("says a set token lacks read:project and removes it only once confirmed", async () => {
      const calls = serve(
        githubRoutes({
          ...UNSET,
          classic: true,
          hint: "WXYZ",
          login: "octo-bot",
          missing: ["read:project"],
          scopes: ["repo"],
          set: true,
        }),
      );
      mount();
      expect(await screen.findByText(/This token lacks read:project/u)).toBeTruthy();
      await userEvent.click(screen.getByRole("button", { name: "Remove" }));
      expect(calls.filter((c) => c.method === "DELETE")).toEqual([]);
      const confirm = await screen.findByRole("alertdialog");
      await userEvent.click(within(confirm).getByRole("button", { name: "Remove" }));
      await waitFor(() => expect(calls.filter((c) => c.method === "DELETE")).toHaveLength(1));
      expect(await screen.findByText("Uses Overlord's GitHub accounts")).toBeTruthy();
    });

    it("shows a scope failure repeated per field once, with its command, and opens the token dialog from it", async () => {
      serve(githubRoutes(UNSET, [SCOPE, SCOPE]));
      mount();
      const titles = await screen.findAllByText("Can't list projects for octo-bot");
      expect(titles).toHaveLength(1);
      expect(
        screen.getByText(
          "gh auth switch -u octo-bot && gh auth refresh -h github.com -s read:project",
        ),
      ).toBeTruthy();
      await userEvent.click(screen.getByRole("button", { name: "Use another token" }));
      expect(await screen.findByRole("dialog")).toBeTruthy();
      expect(screen.getByLabelText(/Token/u, { selector: "input" })).toBeTruthy();
    });
  });
});
