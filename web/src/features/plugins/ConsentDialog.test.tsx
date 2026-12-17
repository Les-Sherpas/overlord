import { configureApi } from "@overlord/api/client";
import { pluginsQuery } from "@overlord/api/plugins/query";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { pluginRoutes, REFERENCE_VIEW, REVIEW_VIEW } from "@overlord/api/testing/plugins";
import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { webPlatform } from "@/platform";
import { ConsentDialog } from "./ConsentDialog";

const PLUGIN = REVIEW_VIEW.plugins[0];

beforeAll(() => {
  configureApi(webPlatform, new QueryClient());
});

function PluginList() {
  useQuery(pluginsQuery("/test/workspace"));
  return null;
}

function renderDialog(onOpenChange = vi.fn()) {
  if (PLUGIN === undefined) {
    throw new Error("the review view has a plugin");
  }
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <PluginList />
      <ConsentDialog onOpenChange={onOpenChange} open plugin={PLUGIN} vocab={{}} />
    </QueryClientProvider>,
  );
  return { onOpenChange, queryClient };
}

describe("ConsentDialog", () => {
  it("shows the name, version, screens, each permission in its tier with exact scopes, and the omp components", () => {
    serve(pluginRoutes(REVIEW_VIEW));
    renderDialog();
    const dialog = screen.getByRole("dialog", { name: "Allow reference?" });
    expect(within(dialog).getByText("Version 1.0.0")).toBeTruthy();
    expect(within(dialog).getByText("Reference")).toBeTruthy();
    expect(within(dialog).getByText("Workspace, read")).toBeTruthy();
    expect(within(dialog).getByText("Read your sessions in this workspace")).toBeTruthy();
    expect(within(dialog).getByText("Outside Overlord")).toBeTruthy();
    expect(
      within(dialog).getByText(
        "Open pages on https://github.com: data this plugin reads can be put in the address",
      ),
    ).toBeTruthy();
    expect(within(dialog).getByText("Skill review")).toBeTruthy();
    expect(within(dialog).getByText("MCP server docs (stdio): npx -y @scope/docs")).toBeTruthy();
    expect(within(dialog).getByText(/run in omp, unsandboxed/u)).toBeTruthy();
  });

  it("says a plugin that asks for nothing asks for nothing, and lists no omp components", () => {
    serve(pluginRoutes());
    const plugin = REFERENCE_VIEW.plugins[0];
    if (plugin === undefined) {
      throw new Error("the reference view has a plugin");
    }
    render(
      <QueryClientProvider client={new QueryClient()}>
        <ConsentDialog onOpenChange={vi.fn()} open plugin={plugin} vocab={{}} />
      </QueryClientProvider>,
    );
    expect(screen.getByText(/asks for nothing beyond its name/u)).toBeTruthy();
    expect(screen.queryByText("What it gives your sessions")).toBeNull();
  });

  it("allows under the plugin's current grant key, reads the list again and closes", async () => {
    const calls = serve(pluginRoutes(REVIEW_VIEW));
    const { onOpenChange } = renderDialog();
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    calls.length = 0;
    await userEvent.click(screen.getByRole("button", { name: "Allow" }));
    await vi.waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(calls).toMatchObject([
      {
        body: { grant_key: "key-new" },
        method: "POST",
        path: "/api/plugins/reference%40overlord/allow",
      },
      { method: "GET", path: "/api/plugins" },
    ]);
  });

  it("shows overlordd's refusal when the plugin changed meanwhile, reads the list again and stays open", async () => {
    const calls = serve({
      ...pluginRoutes(REVIEW_VIEW),
      "POST /api/plugins/:id/allow": () =>
        Response.json({ error: "the plugin changed since it was shown" }, { status: 409 }),
    });
    const { onOpenChange } = renderDialog();
    await userEvent.click(screen.getByRole("button", { name: "Allow" }));
    expect((await screen.findByRole("alert")).textContent).toBe(
      "the plugin changed since it was shown",
    );
    expect(onOpenChange).not.toHaveBeenCalled();
    await vi.waitFor(() =>
      expect(calls.at(-1)).toMatchObject({ method: "GET", path: "/api/plugins" }),
    );
  });

  it("closes on Cancel without asking overlordd anything", async () => {
    const calls = serve(pluginRoutes(REVIEW_VIEW));
    const { onOpenChange } = renderDialog();
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(calls.map((call) => call.method)).toEqual(["GET"]);
  });
});
