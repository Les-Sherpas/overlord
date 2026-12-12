import type { SettingRow, UpgradeStatus } from "@overlord/api/client/types.gen";
import { useChangeStream } from "@overlord/api/shell/useChangeStream";
import { type Call, type Handler, notFound, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { draftKey } from "@overlord/core/chat/draft";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  Outlet,
  RouterProvider,
} from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ThemeProvider } from "next-themes";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { SidebarProvider } from "@/components/ui/sidebar";
import { TooltipProvider } from "@/components/ui/tooltip";
import { composerDrafts } from "@/features/chat/drafts";
import { pageKey } from "@/lib/keys";
import { FakeEventSource } from "@/test/fakeEventSource";
import { Footer } from "./Footer";

const A = "0.3.0";
const B = "0.4.0";
const PROJECT = "/test/workspace";

const AVAILABLE: UpgradeStatus = {
  auto: false,
  check_error: null,
  checked_ts: 1_800_000_000,
  fire_ts: null,
  host_managed: null,
  installs_now: true,
  log_tail: null,
  installed: A,
  installed_commit: "a".repeat(40),
  installed_why: null,
  requested_by_hand_ts: null,
  latest: B,
  notes_url: "https://github.com/Les-Sherpas/overlord/releases/tag/v0.4.0",
  outcome: null,
  workspace: "/perso/workspace",
  requested_ts: null,
  state: "available",
  target: B,
};
const CURRENT: UpgradeStatus = { ...AVAILABLE, state: "current", target: null };

let status: UpgradeStatus | null = AVAILABLE;
let calls: Call[] = [];
/** overlordd restarting: every request is refused, as the browser sees a closed port. */
let down = false;
/** How many times the menu asked for the settings. */
let settingsAsked = 0;

/** `answer` while overlordd is up, a refused connection while it restarts. */
const up =
  (answer: Handler): Handler =>
  (received) => {
    if (down) {
      throw new TypeError("Failed to fetch");
    }
    return answer(received);
  };

const AUTO: SettingRow = {
  applies: "live",
  changed: true,
  control: { k: "switch" },
  id: "upgrade.auto",
  label: "Upgrade automatically",
  note: "",
  section: "Upgrade",
  source: "settings",
  tab: "automation",
  value: "on",
  visible: true,
};

/** The shell's change stream, without the shell. */
function StreamProbe() {
  useChangeStream(PROJECT);
  return null;
}

/** overlordd's cell, as the strip draws it, in the rail's provider, with a sign-in page to land on. */
function renderFooter(): void {
  const root = createRootRoute({
    component: () => (
      <SidebarProvider>
        <Footer onSettings={() => (settingsAsked += 1)} />
        <StreamProbe />
        <Outlet />
      </SidebarProvider>
    ),
  });
  const login = createRoute({
    component: () => <p>the sign-in page</p>,
    getParentRoute: () => root,
    path: "/login",
  });
  const home = createRoute({ component: () => null, getParentRoute: () => root, path: "/" });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root.addChildren([home, login]),
  });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <ThemeProvider attribute="class" defaultTheme="system" enableSystem storageKey="overlord-theme">
      <TooltipProvider delay={300}>
        <QueryClientProvider client={queryClient}>
          <RouterProvider router={router} />
        </QueryClientProvider>
      </TooltipProvider>
    </ThemeProvider>,
  );
}

/** Opens the actions menu from the footer, once it says `line`. */
async function openMenu(line: RegExp): Promise<HTMLElement> {
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: line }));
  return screen.findByRole("menu");
}

beforeEach(() => {
  status = AVAILABLE;
  down = false;
  settingsAsked = 0;
  calls = serve({
    "GET /api/snapshot": up(() => fixture),
    "GET /api/upgrade": up((received) => status ?? notFound(received)),
    "POST /api/auth/logout": up(() => ({ ok: true })),
    "GET /api/restart": up(() => ({ refusal: null, started_ts: 1_800_000_000 })),
    "POST /api/upgrade": up(() => ({
      action: "handed-off",
      installed: A,
      log: "/w/.overlord/upgrade.log",
      notes_url: AVAILABLE.notes_url,
      row: 1,
      target: B,
    })),
    "POST /api/upgrade/cancel": up(() => ({ cancelled: B })),
    "PUT /api/settings/:id": up(() => AUTO),
  });
});

afterEach(() => {
  localStorage.clear();
  document.documentElement.classList.remove("dark");
  document.documentElement.style.colorScheme = "";
});

describe("overlordd's cell", () => {
  it("names the installed version and the upgrade's state on the block that opens the menu", async () => {
    renderFooter();
    await openMenu(/^overlord 0\.3\.0: Update available · 0\.4\.0\. Actions$/u);
    cleanup();
    status = CURRENT;
    renderFooter();
    await openMenu(/^overlord 0\.3\.0: Up to date\. Actions$/u);
  });

  it("opens the upgrade dialog from the menu and upgrades to the target it shows", async () => {
    const user = userEvent.setup();
    renderFooter();
    await openMenu(/Update available/u);
    await user.click(screen.getByRole("menuitem", { name: /^Upgrade…/u }));
    expect(await screen.findByRole("link", { name: "Release notes for 0.4.0" })).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Upgrade now" }));
    await waitFor(() =>
      expect(calls).toContainEqual({
        body: { target: B },
        method: "POST",
        path: "/api/upgrade",
        query: {},
      }),
    );
  });

  it("turns auto-upgrade on in the host's own settings", async () => {
    const user = userEvent.setup();
    renderFooter();
    await openMenu(/Update available/u);
    await user.click(screen.getByRole("menuitem", { name: /^Upgrade…/u }));
    await user.click(await screen.findByRole("switch", { name: "Upgrade automatically" }));
    await waitFor(() =>
      expect(calls).toContainEqual({
        body: { value: "on" },
        method: "PUT",
        path: "/api/settings/upgrade.auto",
        query: { project: "/perso/workspace" },
      }),
    );
  });

  it("offers Cancel countdown while armed", async () => {
    const user = userEvent.setup();
    status = { ...AVAILABLE, fire_ts: 1_800_000_600, state: "armed" };
    renderFooter();
    await openMenu(/Upgrading at/u);
    await user.click(screen.getByRole("menuitem", { name: /^Upgrade…/u }));
    await user.click(await screen.findByRole("button", { name: "Cancel countdown" }));
    await waitFor(() =>
      expect(calls).toContainEqual({
        body: undefined,
        method: "POST",
        path: "/api/upgrade/cancel",
        query: {},
      }),
    );
  });

  it("offers no upgrade while one runs, and no Upgrade item when overlordd has no upgrade route", async () => {
    const user = userEvent.setup();
    status = { ...AVAILABLE, requested_ts: 1_800_000_000, state: "running" };
    renderFooter();
    await openMenu(/Upgrading…/u);
    await user.click(screen.getByRole("menuitem", { name: /^Upgrade…/u }));
    await screen.findByRole("dialog");
    expect(screen.queryByRole("button", { name: "Upgrade now" })).toBeNull();
    cleanup();
    calls.length = 0;
    status = null;
    renderFooter();
    await waitFor(() => expect(calls.some((c) => c.path === "/api/upgrade")).toBe(true));
    const menu = await openMenu(/^overlord: Connected\. Actions$/u);
    expect(within(menu).queryByRole("menuitem", { name: /Upgrade/u })).toBeNull();
    expect(within(menu).getByRole("menuitem", { name: "Sign out" })).toBeTruthy();
  });

  it("follows a running upgrade through overlordd's restart to Up to date, with no reload", async () => {
    status = { ...AVAILABLE, requested_ts: 1_800_000_000, state: "running" };
    renderFooter();
    await screen.findByRole("button", { name: /Upgrading…/u });
    const stream = FakeEventSource.last();
    act(() => stream.open());
    // overlordd stops for the restart: the stream drops, and the browser's retries meet a closed port.
    down = true;
    act(() => stream.fail());
    // The new release answers: the stream opens again, and every read is taken anew.
    down = false;
    status = { ...CURRENT, installed: B };
    act(() => stream.open());
    expect(
      await screen.findByRole("button", { name: /^overlord 0\.4\.0: Up to date/u }),
    ).toBeTruthy();
  });

  it("switches the document to the dark palette from the Theme submenu", async () => {
    const user = userEvent.setup();
    renderFooter();
    await openMenu(/Update available/u);
    await user.click(screen.getByRole("menuitem", { name: "Theme" }));
    // jsdom has no layout, so a pointer moving into the submenu leaves the trigger and closes it: the click goes straight
    // to the item. Playwright clicks through for real.
    fireEvent.click(await screen.findByRole("menuitemradio", { name: "Dark" }));
    expect(document.documentElement.classList.contains("dark")).toBe(true);
  });

  it("turns the one-key shortcuts off from the menu, after which the page reads no / or A", async () => {
    const user = userEvent.setup();
    renderFooter();
    await openMenu(/Update available/u);
    const item = screen.getByRole("menuitemcheckbox", { name: "One-key shortcuts" });
    expect(item.getAttribute("aria-checked")).toBe("true");
    await user.click(item);
    expect(pageKey(new KeyboardEvent("keydown", { key: "a" }))).toBe(false);
    // A checkbox item leaves the menu open, showing the switch as it now stands.
    expect(item.getAttribute("aria-checked")).toBe("false");
  });

  it("asks for the settings from the menu", async () => {
    const user = userEvent.setup();
    renderFooter();
    await openMenu(/Update available/u);
    await user.click(screen.getByRole("menuitem", { name: /^Settings…/u }));
    expect(settingsAsked).toBe(1);
  });

  it("signs out and lands on the sign-in page", async () => {
    const user = userEvent.setup();
    renderFooter();
    await openMenu(/Update available/u);
    await user.click(screen.getByRole("menuitem", { name: "Sign out" }));
    expect(await screen.findByText("the sign-in page")).toBeTruthy();
    expect(calls).toContainEqual({
      body: undefined,
      method: "POST",
      path: "/api/auth/logout",
      query: {},
    });
  });

  it("leaves no chat draft behind when signing out", async () => {
    composerDrafts.save(draftKey("p", "alpha"), {
      caret: 5,
      cited: [],
      files: [],
      images: [],
      refs: [],
      text: "draft",
    });
    const user = userEvent.setup();
    renderFooter();
    await openMenu(/Update available/u);
    await user.click(screen.getByRole("menuitem", { name: "Sign out" }));
    expect(await screen.findByText("the sign-in page")).toBeTruthy();
    expect(composerDrafts.load(draftKey("p", "alpha"))).toBeNull();
    expect(window.localStorage.length).toBe(0);
  });

  it("lists Restart overlord directly below Sign out and asks before restarting", async () => {
    const user = userEvent.setup();
    renderFooter();
    const menu = await openMenu(/Update available/u);
    const items = within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent);
    expect(items.slice(-2)).toEqual(["Sign out", "Restart overlord"]);
    await user.click(within(menu).getByRole("menuitem", { name: "Restart overlord" }));
    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).getByRole("button", { name: "Restart overlord" })).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(calls.filter((c) => c.path === "/api/restart" && c.method === "POST")).toEqual([]);
  });
});
