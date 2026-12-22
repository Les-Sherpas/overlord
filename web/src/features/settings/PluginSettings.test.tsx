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
    await waitFor(() => expect(screen.queryByText(/The label must start/u)).toBeNull());
    await waitFor(() => expect(save.disabled).toBe(true));
    expect(input.value).toBe("NOTE draft");
    expect(calls.filter((c) => c.method === "PUT").map((c) => c.body)).toEqual([
      { value: "draft" },
      { value: "NOTE draft" },
    ]);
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
    await waitFor(() => expect(screen.queryByText(/Board not available/u)).toBeNull());
    await waitFor(() => expect(save.disabled).toBe(true));
    expect(input.value).toBe("acme/12");
    expect(calls.filter((c) => c.method === "PUT").map((c) => c.body)).toEqual([
      { value: "acme/12" },
      { value: "acme/12" },
    ]);
  });

  it("opens a blank GitHub token field after Cancel and after a successful save", async () => {
    let token: PluginGithubTokenView = {
      classic: false,
      hint: null,
      login: null,
      missing: [],
      problem: null,
      scopes: [],
      secret: "perso/PLUGIN_EXAMPLE",
      set: false,
    };
    renderPane(settingPlugin([], true), {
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
    await userEvent.type(first.getByLabelText("Token"), "example only");
    await userEvent.click(first.getByRole("button", { name: "Cancel" }));

    await userEvent.click(screen.getByRole("button", { name: "Set token" }));
    const second = within(await screen.findByRole("dialog"));
    const input = second.getByLabelText<HTMLInputElement>("Token");
    const save = second.getByRole<HTMLButtonElement>("button", { name: "Save" });
    expect(input.value).toBe("");
    expect(save.disabled).toBe(true);
    await userEvent.type(input, "another example only");
    await userEvent.click(save);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    await userEvent.click(screen.getByRole("button", { name: "Replace" }));
    const third = within(await screen.findByRole("dialog"));
    expect(third.getByLabelText<HTMLInputElement>("Token").value).toBe("");
    expect(third.getByRole<HTMLButtonElement>("button", { name: "Save" }).disabled).toBe(true);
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
