import { configureApi } from "@overlord/api/client";
import type { PluginsView } from "@overlord/api/plugins/query";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { pluginRoutes } from "@overlord/api/testing/plugins";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, describe, expect, it } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { webPlatform } from "@/platform";
import { closeOfTab } from "@/test/dockTabs";
import { lastNotice } from "@/test/notices";
import { DockProvider, useDock } from "./DockProvider";
import { DockTabs } from "./DockTabs";

const screen2 = (id: string, title: string, placement: "resident" | "launcher") => ({
  fill: false,
  icon: "puzzle" as const,
  id,
  order: 10,
  placement,
  title,
});
const VIEW: PluginsView = {
  overlord_version: "10.1.0",
  plugins_enabled: true,
  plugins: [
    {
      components: { mcp_servers: [], skills: [] },
      description: null,
      enabled: true,
      grant: "granted",
      grant_key: "key-p",
      id: "p@m",
      name: "p",
      shown: true,
      source: { kind: "marketplace", marketplace: "m" },
      permissions: [],
      screens: [screen2("main", "Board", "resident"), screen2("more", "Extra", "launcher")],
      settings: [],
      state: { kind: "ok" },
      version: "1.0.0",
    },
  ],
};

function Setters() {
  const dock = useDock();
  return (
    <>
      <button
        onClick={() => dock.screens.setBadge("screen:p@m/main", { count: 3, label: "cards" })}
        type="button"
      >
        badge
      </button>
      <button onClick={() => dock.screens.setSubtitle("screen:p@m/main", "Today")} type="button">
        subtitle
      </button>
      <button onClick={() => dock.terminals.open("t1", "zsh")} type="button">
        terminal
      </button>
      <button onClick={() => dock.prompts.open("Ann")} type="button">
        prompt
      </button>
      <button onClick={() => dock.browsers.open("T1", "Docs")} type="button">
        page
      </button>
      <button onClick={() => dock.browsers.open("T2", "")} type="button">
        untitled page
      </button>
      <button onClick={() => dock.browsers.sync("T1", "Docs · Intro")} type="button">
        retitle page
      </button>
      <output data-testid="tabs">{dock.tabs.join(",")}</output>
    </>
  );
}

async function renderStrip() {
  const root = createRootRoute({
    component: () => (
      <DockProvider main={null} project="/w" workspace="w">
        <DockTabs edge="fold" />
        <Setters />
      </DockProvider>
    ),
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root,
  });
  await router.load();
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <TooltipProvider delay={0}>
        <RouterProvider router={router} />
      </TooltipProvider>
    </QueryClientProvider>,
  );
}

beforeAll(() => {
  configureApi(webPlatform, new QueryClient());
});

describe("the strip with plugin screens", () => {
  it("lists a resident screen after Dashboard, with its icon and no ×, and a launcher screen only in the + menu", async () => {
    serve({ ...pluginRoutes(VIEW), "GET /api/snapshot": () => fixture });
    await renderStrip();
    const board = await screen.findByRole("tab", { name: /Board/u });
    expect(board.querySelector("svg")).not.toBeNull();
    expect(board.nextElementSibling).toBeNull();
    expect(board.getAttribute("aria-keyshortcuts")).toBeNull();
    expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual([
      "Dashboard",
      "Board",
    ]);
    expect(screen.queryByRole("tab", { name: "Extra" })).toBeNull();
  });

  it("opens a launcher screen from the + menu as a closable tab, and closing it brings the entry back", async () => {
    serve({ ...pluginRoutes(VIEW), "GET /api/snapshot": () => fixture });
    await renderStrip();
    await userEvent.click(await screen.findByRole("button", { name: "Open a screen" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Extra" }));
    const extra = await screen.findByRole("tab", { name: "Extra" });
    expect(extra.getAttribute("aria-selected")).toBe("true");
    expect(screen.queryByRole("button", { name: "Open a screen" })).toBeNull();
    await userEvent.click(await closeOfTab("Extra", "Close Extra (Delete)"));
    await waitFor(() => expect(screen.queryByRole("tab", { name: "Extra" })).toBeNull());
    expect(screen.getByRole("button", { name: "Open a screen" })).toBeTruthy();
  });

  it("shows the badge a frame set, with its words for a screen reader, and the sub-title as the tab's tooltip", async () => {
    serve({ ...pluginRoutes(VIEW), "GET /api/snapshot": () => fixture });
    await renderStrip();
    const board = await screen.findByRole("tab", { name: /Board/u });
    await userEvent.click(screen.getByRole("button", { name: "badge" }));
    await userEvent.click(screen.getByRole("button", { name: "subtitle" }));
    expect(within(board).getByText(/3 cards/u)).toBeTruthy();
    await userEvent.hover(board);
    expect((await screen.findByRole("tooltip")).textContent).toBe("Board · Today");
  });

  it("keeps the strip as before while overlordd lists no plugin", async () => {
    serve({
      ...pluginRoutes({
        overlord_version: "10.1.0",
        plugins_enabled: true,
        plugins: [],
      }),
      "GET /api/snapshot": () => fixture,
    });
    await renderStrip();
    expect(screen.getByRole("tab", { name: "Dashboard" })).toBeTruthy();
    expect(screen.getByTestId("tabs").textContent).toBe("dashboard");
  });
});

describe("the strip's own tabs", () => {
  beforeAll(() => {
    // jsdom draws no layout: a tab the keyboard lands on has nothing to scroll into view.
    Element.prototype.scrollIntoView = () => undefined;
  });

  it("names a terminal and a prompt tab, steps through the tabs from the keyboard and closes the shown one on Delete", async () => {
    serve({ ...pluginRoutes(VIEW), "GET /api/snapshot": () => fixture });
    await renderStrip();
    await screen.findByRole("tab", { name: /Board/u });
    await userEvent.click(screen.getByRole("button", { name: "terminal" }));
    await userEvent.click(screen.getByRole("button", { name: "prompt" }));
    expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual([
      "Dashboard",
      "Board",
      "zsh",
      "Prompt · Ann",
    ]);
    const prompt = screen.getByRole("tab", { name: "Prompt · Ann" });
    expect(prompt.getAttribute("aria-selected")).toBe("true");
    expect(prompt.getAttribute("aria-keyshortcuts")).toBe("Delete Backspace");
    prompt.focus();
    await userEvent.keyboard("{ArrowRight}");
    expect(document.activeElement?.textContent).toBe("Dashboard");
    await userEvent.keyboard("{ArrowLeft}");
    expect(document.activeElement?.textContent).toBe("Prompt · Ann");
    await userEvent.keyboard("{Home}");
    expect(screen.getByRole("tab", { name: "Dashboard" }).getAttribute("aria-selected")).toBe(
      "true",
    );
    await userEvent.keyboard("{Delete}");
    expect(screen.getAllByRole("tab")).toHaveLength(4);
    await userEvent.keyboard("{End}");
    await userEvent.keyboard("{Delete}");
    await waitFor(() => expect(screen.queryByRole("tab", { name: "Prompt · Ann" })).toBeNull());
    expect(document.activeElement?.textContent).toBe("Dashboard");
  });

  it("names a server-browser tab after its page, keeps one tab per page, follows a new title and closes on Delete", async () => {
    serve({ ...pluginRoutes(VIEW), "GET /api/snapshot": () => fixture });
    await renderStrip();
    await screen.findByRole("tab", { name: /Board/u });
    await userEvent.click(screen.getByRole("button", { name: "page" }));
    await userEvent.click(screen.getByRole("button", { name: "untitled page" }));
    await userEvent.click(screen.getByRole("button", { name: "page" }));
    expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual([
      "Dashboard",
      "Board",
      "Docs",
      "Browser tab",
    ]);
    expect(screen.getByRole("tab", { name: "Docs" }).getAttribute("aria-selected")).toBe("true");

    await userEvent.click(screen.getByRole("button", { name: "retitle page" }));
    expect(screen.getByRole("tab", { name: "Docs · Intro" })).toBeTruthy();

    screen.getByRole("tab", { name: "Docs · Intro" }).focus();
    await userEvent.keyboard("{Delete}");
    await waitFor(() => expect(screen.queryByRole("tab", { name: "Docs · Intro" })).toBeNull());
    expect(screen.getByTestId("tabs").textContent).toBe("dashboard,screen:p@m/main,browser:T2");
  });

  it("says why when overlordd refuses to end a closed terminal's shell", async () => {
    serve({
      ...pluginRoutes(VIEW),
      "DELETE /api/terminals/:id": () => Response.json({ error: "busy" }, { status: 409 }),
      "GET /api/snapshot": () => fixture,
    });
    await renderStrip();
    await screen.findByRole("tab", { name: /Board/u });
    await userEvent.click(screen.getByRole("button", { name: "terminal" }));
    await userEvent.click(await closeOfTab("zsh", "Close zsh (Delete)"));
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({
        area: "Actions",
        kind: "error",
        title: "Couldn't end the terminal's shell",
      }),
    );
    expect(screen.queryByRole("tab", { name: "zsh" })).toBeNull();
  });
});
