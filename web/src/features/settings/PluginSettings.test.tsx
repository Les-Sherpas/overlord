import type { PluginGithubTokenView, PluginsView, SettingDecl } from "@overlord/api/plugins/query";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { MARKETPLACES_VIEW, REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { pluginSettingsAnchor } from "@overlord/core/plugins/githubProblem";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PluginsPane } from "./PluginsPane";

const PROJECT = "/test/workspace";

function renderPane(view: PluginsView, routes: Parameters<typeof serve>[0]): Call[] {
  const calls = serve({
    "GET /api/egress": () => ({ hosts: [], secrets: [] }),
    "GET /api/plugins": () => view,
    "GET /api/plugins/marketplaces": () => MARKETPLACES_VIEW,
    "GET /api/settings": () => ({ ...STORY_SETTINGS, rows: [] }),
    ...routes,
  });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <PluginsPane onSection={vi.fn()} project={PROJECT} />
    </QueryClientProvider>,
  );
  return calls;
}

const PLUGIN_ID = "reference@overlord";
const LABEL: SettingDecl = {
  key: "label",
  pattern: "(?i)^note [a-z]+$",
  title: "Label",
  type: "text",
};
const BOARD: SettingDecl = {
  key: "board",
  suggest: "github-projects",
  title: "Board",
  type: "text",
};
const PROJECTS = [
  { detail: "acme/4", label: "Product board", value: "acme/4" },
  { detail: "acme/12", label: "Platform board", value: "acme/12" },
  { detail: "acme/14", label: "Roadmap", value: "acme/14" },
];
const UNSET_TOKEN: PluginGithubTokenView = {
  classic: false,
  hint: null,
  login: null,
  missing: [],
  problem: null,
  scopes: [],
  secret: "perso/PLUGIN_EXAMPLE",
  set: false,
};

function settingPlugin(settings: SettingDecl[], github = false): PluginsView {
  return {
    ...REFERENCE_VIEW,
    plugins: REFERENCE_VIEW.plugins.map((plugin) => ({
      ...plugin,
      permissions: github ? [{ kind: "github.read", owners: ["acme"] }] : plugin.permissions,
      settings,
    })),
  };
}

function renderBoard(saved: string) {
  return renderPane(settingPlugin([BOARD]), {
    "GET /api/plugins/:id/settings": () => ({ values: { board: null } }),
    "GET /api/plugins/:id/settings/board/suggestions": () => ({
      notes: [],
      problems: [],
      suggestions: PROJECTS,
    }),
    "PUT /api/plugins/:id/settings/board": () => ({ values: { board: saved } }),
  });
}

async function expectAcknowledged(
  input: HTMLInputElement,
  save: HTMLButtonElement,
  saved: string,
  edit: string,
) {
  expect(input.value).toBe(saved);
  // An unchanged draft and a pending write both disable Save. A fresh edit lets it
  // re-enable only after settlement, and returning to the saved value makes it clean.
  await userEvent.clear(input);
  await userEvent.type(input, edit);
  await waitFor(() => expect(save.disabled).toBe(false));
  await userEvent.clear(input);
  await userEvent.type(input, saved);
  expect(save.disabled).toBe(true);
}

afterEach(() => cleanup());

describe("plugin settings", () => {
  it("lets the daemon validate a Rust pattern and retains a refused label for correction", async () => {
    let saved = "Note before";
    const calls = renderPane(settingPlugin([LABEL]), {
      "GET /api/plugins/:id/settings": () => ({ values: { label: saved } }),
      "PUT /api/plugins/:id/settings/label": ({ body }) => {
        if (
          typeof body === "object" &&
          body !== null &&
          "value" in body &&
          body.value === "NOTE draft"
        ) {
          saved = body.value;
          return { values: { label: saved } };
        }
        return Response.json({ error: "The label must start with 'note'." }, { status: 400 });
      },
    });
    const input = await screen.findByRole<HTMLInputElement>("textbox", { name: "Label" });
    const save = screen.getByRole<HTMLButtonElement>("button", { name: "Save" });
    await waitFor(() => expect(input.value).toBe("Note before"));
    await userEvent.clear(input);
    await userEvent.type(input, "draft");
    await userEvent.click(save);
    expect(await screen.findByText(/The label must start/u)).toBeTruthy();
    expect(input.value).toBe("draft");
    expect(save.disabled).toBe(false);

    await userEvent.type(input, "NOTE ", { initialSelectionEnd: 0, initialSelectionStart: 0 });
    await userEvent.click(save);
    await waitFor(() =>
      expect(calls.filter((c) => c.method === "PUT").map((c) => c.body)).toEqual([
        { value: "draft" },
        { value: "NOTE draft" },
      ]),
    );
    await expectAcknowledged(input, save, "NOTE draft", "Note another");
    expect(screen.queryByText(/The label must start/u)).toBeNull();
  });

  it("keeps the submitted label visible while saving and does not erase subsequent typing", async () => {
    let acknowledge!: () => void;
    const pending = new Promise<void>((resolve) => {
      acknowledge = resolve;
    });
    let saved = "Note before";
    const calls = renderPane(settingPlugin([LABEL]), {
      "GET /api/plugins/:id/settings": () => ({ values: { label: saved } }),
      "PUT /api/plugins/:id/settings/label": async () => {
        await pending;
        saved = "Note submitted";
        return { values: { label: saved } };
      },
    });
    const input = await screen.findByRole<HTMLInputElement>("textbox", { name: "Label" });
    const save = screen.getByRole<HTMLButtonElement>("button", { name: "Save" });
    await waitFor(() => expect(input.value).toBe("Note before"));
    await userEvent.clear(input);
    await userEvent.type(input, "Note submitted");
    await userEvent.click(save);
    await waitFor(() =>
      expect(calls.find((c) => c.method === "PUT")?.body).toEqual({ value: "Note submitted" }),
    );
    expect(input.value).toBe("Note submitted");
    expect(save.disabled).toBe(true);
    await userEvent.clear(input);
    await userEvent.type(input, "Note next");
    acknowledge();

    await waitFor(() => expect(save.disabled).toBe(false));
    expect(input.value).toBe("Note next");
  });

  it("narrows the board suggestions as the user types and saves the keyboard pick", async () => {
    const calls = renderBoard("acme/14");
    const board = await screen.findByRole<HTMLInputElement>("combobox", { name: "Board" });
    await waitFor(() => expect(board.disabled).toBe(false));
    await userEvent.click(board);
    expect(await screen.findAllByRole("option")).toHaveLength(3);
    await userEvent.type(board, "roadmap");
    const options = screen.getAllByRole("option");
    expect(options).toEqual([screen.getByRole("option", { name: /Roadmap/u })]);
    await userEvent.keyboard("{ArrowDown}{Enter}");
    await waitFor(() =>
      expect(calls.filter((c) => c.method === "PUT")).toEqual([
        expect.objectContaining({
          body: { value: "acme/14" },
          path: "/api/plugins/reference%40overlord/settings/board",
          query: { project: PROJECT },
        }),
      ]),
    );
  });

  it("saves a typed owner and board number that no suggestion lists", async () => {
    const calls = renderBoard("other/7");
    const board = await screen.findByRole<HTMLInputElement>("combobox", { name: "Board" });
    await waitFor(() => expect(board.disabled).toBe(false));
    await userEvent.type(board, "other/7");
    await userEvent.tab();
    await userEvent.tab();
    expect(board.value).toBe("other/7");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(calls.filter((c) => c.method === "PUT")).toEqual([
        expect.objectContaining({
          body: { value: "other/7" },
          path: "/api/plugins/reference%40overlord/settings/board",
        }),
      ]),
    );
  });

  it("keeps a picked board as a retryable draft when its write is refused", async () => {
    let saved = "acme/4";
    let refuse = true;
    const calls = renderPane(settingPlugin([BOARD]), {
      "GET /api/plugins/:id/settings": () => ({ values: { board: saved } }),
      "GET /api/plugins/:id/settings/board/suggestions": () => ({
        notes: [],
        problems: [],
        suggestions: [{ detail: "acme/12", label: "Platform board", value: "acme/12" }],
      }),
      "PUT /api/plugins/:id/settings/board": () => {
        if (refuse) {
          return Response.json({ error: "Board not available." }, { status: 409 });
        }
        saved = "acme/12";
        return { values: { board: saved } };
      },
    });
    const input = await screen.findByRole<HTMLInputElement>("combobox", { name: "Board" });
    const save = screen.getByRole<HTMLButtonElement>("button", { name: "Save" });
    await waitFor(() => expect(input.value).toBe("acme/4"));
    await userEvent.click(screen.getByRole("button", { name: "Show options" }));
    await userEvent.click(await screen.findByRole("option", { name: /Platform board/u }));
    expect(await screen.findByText(/Board not available/u)).toBeTruthy();
    expect(input.value).toBe("acme/12");
    expect(save.disabled).toBe(false);

    refuse = false;
    await userEvent.click(save);
    await waitFor(() =>
      expect(calls.filter((c) => c.method === "PUT").map((c) => c.body)).toEqual([
        { value: "acme/12" },
        { value: "acme/12" },
      ]),
    );
    await expectAcknowledged(input, save, "acme/12", "acme/13");
    expect(screen.queryByText(/Board not available/u)).toBeNull();
  });

  it("opens a blank GitHub token field after Cancel and after a successful save", async () => {
    let token = UNSET_TOKEN;
    const calls = renderPane(settingPlugin([], true), {
      "GET /api/plugins/:id/settings": () => ({ values: {} }),
      "GET /api/plugins/:id/github-token": () => token,
      "PUT /api/plugins/:id/github-token": () => {
        token = { ...token, hint: "only", set: true };
        return token;
      },
    });
    const open = await screen.findByRole("button", { name: "Set token" });
    await waitFor(() => expect(open.hasAttribute("disabled")).toBe(false));
    await userEvent.click(open);
    const first = within(await screen.findByRole("dialog"));
    const field = first.getByLabelText<HTMLInputElement>("Token");
    expect(field.type).toBe("password");
    await userEvent.type(field, "example only");
    await userEvent.click(first.getByRole("button", { name: "Cancel" }));
    expect(calls.filter((c) => c.method === "PUT")).toEqual([]);

    await userEvent.click(screen.getByRole("button", { name: "Set token" }));
    const second = within(await screen.findByRole("dialog"));
    const input = second.getByLabelText<HTMLInputElement>("Token");
    const save = second.getByRole<HTMLButtonElement>("button", { name: "Save" });
    expect(input.value).toBe("");
    expect(save.disabled).toBe(true);
    const submitted = "another example only";
    await userEvent.type(input, submitted);
    await userEvent.click(save);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(calls.filter((c) => c.method === "PUT")).toEqual([
      expect.objectContaining({
        body: { token: submitted },
        path: "/api/plugins/reference%40overlord/github-token",
      }),
    ]);

    await userEvent.click(screen.getByRole("button", { name: "Replace" }));
    const third = within(await screen.findByRole("dialog"));
    expect(third.getByLabelText<HTMLInputElement>("Token").value).toBe("");
    expect(third.getByRole<HTMLButtonElement>("button", { name: "Save" }).disabled).toBe(true);
  });

  it("removes a set token only after confirming removal", async () => {
    let token: PluginGithubTokenView = {
      ...UNSET_TOKEN,
      classic: true,
      hint: "only",
      login: "example-reader",
      missing: ["read:project"],
      scopes: ["repo"],
      set: true,
    };
    const calls = renderPane(settingPlugin([], true), {
      "GET /api/plugins/:id/settings": () => ({ values: {} }),
      "GET /api/plugins/:id/github-token": () => token,
      "DELETE /api/plugins/:id/github-token": () => {
        token = UNSET_TOKEN;
        return token;
      },
    });
    expect(await screen.findByText(/This token lacks read:project/u)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    const confirm = await screen.findByRole("alertdialog");
    expect(calls.filter((c) => c.method === "DELETE")).toEqual([]);
    await userEvent.click(within(confirm).getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("Uses Overlord's GitHub accounts")).toBeTruthy();
    expect(calls.filter((c) => c.method === "DELETE")).toEqual([
      expect.objectContaining({ path: "/api/plugins/reference%40overlord/github-token" }),
    ]);
  });

  it.each([
    { hash: "%E0%A4%A", scrolls: false },
    { hash: encodeURIComponent(pluginSettingsAnchor(PLUGIN_ID)), scrolls: true },
  ])("scrolls only for a valid settings anchor (#$hash)", async ({ hash, scrolls }) => {
    const url = `${window.location.pathname}${window.location.search}`;
    const scroll = vi.fn(function (this: Element) {
      return this.id;
    });
    // jsdom does not expose scrollIntoView.
    Reflect.set(Element.prototype, "scrollIntoView", scroll);
    window.history.replaceState(null, "", `${url}#${hash}`);
    try {
      renderPane(settingPlugin([LABEL]), {
        "GET /api/plugins/:id/settings": () => ({ values: { label: "Note before" } }),
      });
      const input = await screen.findByRole<HTMLInputElement>("textbox", { name: "Label" });
      await waitFor(() => expect(input.value).toBe("Note before"));
      if (scrolls) {
        expect(scroll).toHaveReturnedWith(pluginSettingsAnchor(PLUGIN_ID));
      } else {
        expect(scroll).not.toHaveBeenCalled();
      }
    } finally {
      window.history.replaceState(null, "", url);
      Reflect.deleteProperty(Element.prototype, "scrollIntoView");
    }
  });
});
