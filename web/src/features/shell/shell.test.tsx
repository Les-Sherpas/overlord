import type { WorkspaceListing } from "@overlord/api/client/types.gen";
import { zTodos } from "@overlord/api/client/zod.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import { type Call, notFound, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { todosPage } from "@overlord/api/testing/todos";
import { DOWN_AFTER_MS } from "@overlord/core/shell/notAnswering";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
  useRouterState,
} from "@tanstack/react-router";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ThemeProvider } from "next-themes";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { FakeEventSource } from "@/test/fakeEventSource";
import { stubMatchMedia } from "@/test/matchMedia";
import { Shell } from "./Shell";

let workspaces: WorkspaceListing[] = [];
/** What the shell asked overlordd. */
let calls: Call[] = [];
/** Whether the snapshot says an rpc child holds the main session. */
let mainBound = true;
/** Whether overlordd's processing queue admits (`processes.enabled` on and its pass running). */
let processesOn = true;
/** How many times the shell read the queue: the off test waits for one before it looks. */
let processesReads = 0;
/** The served snapshot, reshaped: a test changes what it runs or what needs attention. */
let reshape: (snapshot: typeof fixture) => unknown = (snapshot) => snapshot;
const axis = {
  sessions: 0,
  builds: 0,
  left: 9000,
  measured: null,
  other: 0,
  reserve: 1000,
  total: 10_000,
};

/** The shell around a page body, for the workspace in the URL or the given default. */
function renderShell(
  project: string,
  path = "/",
  setup = false,
  Page: (props: { readonly project: string }) => ReactNode = () => <p>the page</p>,
) {
  const root = createRootRoute({
    component: function TestShell() {
      const current = useRouterState({
        select: ({ location }) =>
          typeof location.search.project === "string" ? location.search.project : project,
      });
      return (
        <Shell project={current} setup={setup}>
          <Page project={current} />
        </Shell>
      );
    },
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: [path] }),
    routeTree: root,
  });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <ThemeProvider
      attribute="class"
      defaultTheme="system"
      disableTransitionOnChange
      enableSystem
      storageKey="overlord-theme"
    >
      <TooltipProvider delay={300}>
        <QueryClientProvider client={queryClient}>
          <RouterProvider router={router} />
        </QueryClientProvider>
      </TooltipProvider>
    </ThemeProvider>,
  );
  return { queryClient, router };
}

const withProject = (path: string, project: string): string =>
  `${path}?${new URLSearchParams({ project }).toString()}`;

beforeEach(() => {
  calls = serve({
    "GET /api/sessions/:id/status": notFound,
    "GET /api/sessions": () => [
      {
        main: true,
        profile: "lead",
        session: "Ada",
        running: true,
        ticket: null,
        working: true,
        pid: null,
      },
      {
        main: false,
        profile: "worker",
        session: "w1",
        running: true,
        ticket: "B",
        working: false,
        pid: null,
      },
    ],
    // Bob's pane is gone: the one session that needs attention.
    "GET /api/snapshot": () =>
      reshape({
        ...fixture,
        status: {
          ...fixture.status,
          sessions: fixture.status.sessions.map((a) =>
            a.name === "Bob" ? { ...a, pane_gone: true } : a,
          ),
          main_bound: mainBound,
        },
      }),
    "GET /api/processes": () => {
      processesReads += 1;
      return {
        sessions: 1,
        cpu: axis,
        enabled: processesOn,
        entries: [],
        held: null,
        ram: axis,
        source: "declared" as const,
      };
    },
    "GET /api/settings": notFound,
    "GET /api/todos": () => todosPage(zTodos.parse(fixture.todos)),
    "GET /api/upgrade": notFound,
    "GET /api/usage/status": notFound,
    "GET /api/agent-counts": notFound,
    "GET /api/workspaces": () => workspaces,
  });
});

afterEach(() => {
  localStorage.clear();
  mainBound = true;
  processesOn = true;
  reshape = (snapshot) => snapshot;
  document.documentElement.classList.remove("dark");
  document.documentElement.style.colorScheme = "";
});

describe("the signed-in shell", () => {
  it("opens one change stream, for its workspace", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/tasks");
    expect(await screen.findByText("the page")).toBeTruthy();
    expect(FakeEventSource.all.map((s) => s.url)).toEqual([
      "/api/stream?project=%2Ftest%2Fworkspace",
    ]);
  });

  it("clears a page error when a healthy workspace opens at the same path", async () => {
    workspaces = [
      { key: "/broken", name: "Broken" },
      { key: "/healthy", name: "Healthy" },
    ];
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { router } = renderShell(
      "/broken",
      withProject("/tasks", "/broken"),
      false,
      ({ project }) => {
        if (project === "/broken") throw new Error("malformed tasks");
        return <p>healthy tasks</p>;
      },
    );
    expect(await screen.findByRole("heading", { name: "The page failed to load" })).toBeTruthy();

    const filtered = `${withProject("/tasks", "/broken")}&q=pending`;
    router.history.push(filtered);
    await waitFor(() => expect(router.state.location.href).toBe(filtered));
    expect(screen.getByRole("heading", { name: "The page failed to load" })).toBeTruthy();

    router.history.push(withProject("/tasks", "/healthy"));

    expect(await screen.findByText("healthy tasks")).toBeTruthy();
    expect(screen.queryByText("malformed tasks")).toBeNull();
  });

  it("draws the page under a rail: the main session's chat as the home, then sessions, messages and settings", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/tasks");
    expect(await screen.findByText("the page")).toBeTruthy();
    const nav = screen.getByRole("navigation", { name: "Primary" });
    const href = (name: string | RegExp) =>
      within(nav).getByRole("link", { name }).getAttribute("href");
    // The rail's head is identity, not a link: the workspace's name with the product's under it, and the control that
    // folds the rail.
    const head = document.querySelector('[data-sidebar="header"]');
    if (!(head instanceof HTMLElement)) throw new Error("the rail has no head");
    expect(within(head).getByText("Test")).toBeTruthy();
    expect(within(head).queryByRole("link")).toBeNull();
    expect(within(head).getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
    // The home is the rail's first item, inside the navigation, named by the vocabulary's word for the main session and
    // then its generated name. Its state is a dot on the icon, and the item's name carries the word for a reader who
    // cannot see the dot.
    const home = await within(nav).findByRole("link", { name: /^Lead, Ada, Working$/u });
    expect(home.textContent?.trim()).toBe("Lead");
    expect(home.getAttribute("href")).toBe(withProject("/", "/test/workspace"));
    const dot = home.querySelector('[aria-hidden="true"] > span');
    expect(dot?.className).toContain("bg-ok-core");
    await within(nav).findByRole("link", { name: "Processes" });
    await within(nav).findByRole("link", { name: /^Messages/u });
    expect(
      within(nav)
        .getAllByRole("link")
        .map((l) => l.getAttribute("href")?.split("?")[0]),
    ).toEqual([
      "/",
      "/tasks",
      "/messages",
      "/artifacts",
      "/processes",
      "/browser",
      "/roles",
      "/schedules",
      "/memory",
      "/settings",
    ]);
    expect(
      within(nav).getByRole("link", { name: "Settings" }).getAttribute("href")?.split("?")[0],
    ).toBe("/settings");
    expect(href(/^Tasks/u)).toBe(withProject("/tasks", "/test/workspace"));
    expect(
      within(nav)
        .getByRole("link", { name: /^Tasks/u })
        .getAttribute("aria-current"),
    ).toBe("page");
    expect(href(/^Messages/u)).toBe(withProject("/messages", "/test/workspace"));
    expect(href("Artifacts")).toBe(withProject("/artifacts", "/test/workspace"));
    // The swarm's machinery has pages of its own, in the workspace's words for it.
    expect(href(/^Roles & jobs/u)).toBe(withProject("/roles", "/test/workspace"));
    expect(href("Schedules")).toBe(withProject("/schedules", "/test/workspace"));
    expect(screen.queryByRole("navigation", { name: "Breadcrumb" })).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("names the workspace in the rail's head, its key when the workspace has no name", async () => {
    workspaces = [{ key: "/test/workspace", name: null }];
    renderShell("/test/workspace", "/tasks");
    await screen.findByText("/test/workspace");
    const head = document.querySelector('[data-sidebar="header"]');
    if (!(head instanceof HTMLElement)) throw new Error("the rail has no head");
    expect(within(head).getByText("overlord")).toBeTruthy();
    expect(within(head).getByText("/test/workspace")).toBeTruthy();
  });

  it("folds the rail from its head and unfolds it from the mark, focus staying on the control pressed", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    const user = userEvent.setup();
    renderShell("/test/workspace", "/tasks");
    const fold = await screen.findByRole("button", { name: "Collapse sidebar" });
    expect(fold.getAttribute("aria-expanded")).toBe("true");
    await user.click(fold);
    const unfold = await screen.findByRole("button", { name: "Expand sidebar, Test" });
    expect(unfold.getAttribute("aria-expanded")).toBe("false");
    expect(document.activeElement).toBe(unfold);
    await user.click(unfold);
    expect(document.activeElement).toBe(
      await screen.findByRole("button", { name: "Collapse sidebar" }),
    );
  });

  it("keeps the Processes item with the queue off, uncounted, and no queue cell in the strip", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    processesOn = false;
    renderShell("/test/workspace", "/tasks");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    await waitFor(() => expect(processesReads).toBeGreaterThan(0));
    await screen.findByRole("link", { name: /^Lead, Ada/u });
    expect(within(nav).getByRole("link", { name: "Settings" })).toBeTruthy();
    expect(within(nav).getByRole("link", { name: /^Processes$/u })).toBeTruthy();
    expect(screen.queryByRole("link", { name: /queued|no process running/u })).toBeNull();
  });

  it("draws one footer strip under the rail and the page: overlordd's menu, then the queue", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/tasks");
    const strip = await screen.findByRole("contentinfo");
    expect(
      await within(strip).findByRole("button", { name: /^overlord: Connected\. Actions$/u }),
    ).toBeTruthy();
    expect(await within(strip).findByRole("link", { name: "no process running" })).toBeTruthy();
    // One overlordd cell in the whole window, and the strip outside the rail and after the page.
    expect(screen.getAllByRole("button", { name: /^overlord:/u })).toHaveLength(1);
    expect(screen.getByRole("navigation", { name: "Primary" }).contains(strip)).toBe(false);
    const page = screen.getByText("the page");
    expect(page.compareDocumentPosition(strip) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(page.closest("main")?.contains(strip)).toBe(false);
  });

  it("on a phone, draws no strip: overlordd's menu and the queue close the rail's sheet", async () => {
    stubMatchMedia(true);
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    const user = userEvent.setup();
    renderShell("/test/workspace");
    expect(await screen.findByText("the page")).toBeTruthy();
    expect(screen.queryByRole("contentinfo")).toBeNull();
    await user.click(
      within(screen.getByRole("navigation", { name: "Sections" })).getByRole("button", {
        name: "More",
      }),
    );
    const sheet = await screen.findByRole("dialog");
    expect(
      await within(sheet).findByRole("button", { name: /^overlord: Connected\. Actions$/u }),
    ).toBeTruthy();
    expect(await within(sheet).findByRole("link", { name: "no process running" })).toBeTruthy();
  });

  it("counts the running tasks beside Tasks, the sessions needing attention in the danger tone beside them", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    // Ann's ticket runs, Bob's pane is gone (his ticket stopped), and Cy takes a new one.
    reshape = (snapshot) => ({
      ...snapshot,
      table: {
        ...snapshot.table,
        subjects: [
          ...snapshot.table.subjects,
          { ...snapshot.table.subjects[0], closed: null, id: "N", session: "Cy", slug: "new-one" },
        ],
      },
    });
    renderShell("/test/workspace");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    const tasks = await within(nav).findByRole("link", {
      name: /^Tasks, 2 running · 1 agent needs attention$/u,
    });
    const running = within(tasks).getByText("2");
    expect(running.className).toContain("text-muted-foreground");
    const alarm = within(tasks).getByText("1");
    expect(alarm.closest('[data-tone="destructive"]')).not.toBeNull();
    // The words name them both; the digits are not said twice.
    expect(running.closest("[aria-hidden]")?.getAttribute("aria-hidden")).toBe("true");
  });

  it("draws no count on the icon rail: folded, each count is left to the item's name", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    const user = userEvent.setup();
    renderShell("/test/workspace");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    await within(nav).findByRole("link", {
      name: /^Tasks, \d+ running · 1 agent needs attention$/u,
    });
    const drawn = () =>
      [...nav.querySelectorAll("[data-rail-count]")].filter((count) => !count.matches(".sr-only"));
    expect(drawn().length).toBeGreaterThan(0);
    await user.click(await screen.findByRole("button", { name: "Collapse sidebar" }));
    await screen.findByRole("button", { name: "Expand sidebar, Test" });
    expect(drawn()).toEqual([]);
    expect(nav.querySelectorAll("[data-rail-count]").length).toBeGreaterThan(0);
    expect(
      within(nav).getByRole("link", { name: /^Tasks, \d+ running · 1 agent needs attention$/u }),
    ).toBeTruthy();
  });

  it("counts the running tasks alone while no session needs attention", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    // Bob is back: his ticket runs between turns beside Ann's.
    reshape = (snapshot) => ({
      ...snapshot,
      status: {
        ...snapshot.status,
        sessions: snapshot.status.sessions.map((a) => ({ ...a, pane_gone: false })),
      },
    });
    renderShell("/test/workspace");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    const tasks = await within(nav).findByRole("link", { name: /^Tasks, 2 running$/u });
    expect(tasks.querySelector(".text-destructive")).toBeNull();
  });

  it("shows no count at all while nothing runs and nothing needs attention", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    reshape = (snapshot) => ({
      ...snapshot,
      status: {
        ...snapshot.status,
        sessions: snapshot.status.sessions.map((a) => ({ ...a, pane_gone: false })),
      },
      table: {
        ...snapshot.table,
        subjects: snapshot.table.subjects.map((s) => ({
          ...s,
          closed: s.closed ?? "2027-01-15T09:00:00Z",
        })),
      },
    });
    renderShell("/test/workspace");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    // Messages count proves the snapshot and the todos were read.
    await within(nav).findByRole("link", { name: /^Messages\s*2$/u });
    await waitFor(() =>
      expect(within(nav).getByRole("link", { name: /^Tasks/u }).textContent).toBe("Tasks"),
    );
    expect(within(nav).getByRole("link", { name: /^Roles & jobs/u }).textContent).toBe(
      "Roles & jobs",
    );
  });

  it("counts the roles and jobs at work beside Roles & jobs: runs running, the orchestrator in a turn", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    const worker = fixture.status.sessions.find((a) => a.profile === "worker");
    if (worker === undefined) throw new Error("no worker in the fixture");
    reshape = (snapshot) => ({
      ...snapshot,
      status: {
        ...snapshot.status,
        jobs: {
          supervisor: {
            cron: "supervisor",
            last_end: null,
            run: { at: null, detail: null, phase: "running" },
          },
          janitor: {
            cron: "janitor",
            last_end: null,
            run: { at: null, detail: null, phase: "done" },
          },
        },
        scouts: snapshot.status.scouts.map((s) => ({
          ...s,
          run: { ...s.run, phase: "running" },
        })),
        sessions: [
          ...snapshot.status.sessions,
          { ...worker, name: "Orc", pane_gone: false, profile: "orchestrator", status: "working" },
        ],
      },
    });
    renderShell("/test/workspace");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    const roles = await within(nav).findByRole("link", { name: /^Roles & jobs, 3 running$/u });
    expect(within(roles).getByText("3").className).toContain("text-muted-foreground");
  });

  it("gives Roles & jobs no count while the section is hidden", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    reshape = (snapshot) => ({
      ...snapshot,
      sections: { ...snapshot.sections, roles: false },
      status: {
        ...snapshot.status,
        scouts: snapshot.status.scouts.map((s) => ({ ...s, run: { ...s.run, phase: "running" } })),
      },
    });
    renderShell("/test/workspace");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    await within(nav).findByRole("link", { name: /^Tasks, 1 running/u });
    expect(within(nav).getByRole("link", { name: /^Roles & jobs/u }).textContent).toBe(
      "Roles & jobs",
    );
  });

  it("counts the new todos waiting on the user beside Messages", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    // Both fixture todos are new and unseen.
    expect(await within(nav).findByRole("link", { name: /^Messages\s*2$/u })).toBeTruthy();
  });

  it("keeps the Messages item while the todos are off, reads no todo, and counts nothing", async () => {
    reshape = (snapshot) => ({ ...snapshot, sections: { ...snapshot.sections, todos: false } });
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/tasks");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    // The rail's items never come and go: the page's own state says how to turn the todos back on.
    expect(within(nav).getByRole("link", { name: /^Messages$/u })).toBeTruthy();
    expect(calls.map((c) => c.path)).not.toContain("/api/todos");
  });

  it("hides an already loaded Messages count after the todos are switched off", async () => {
    const project = "/test/workspace";
    workspaces = [{ key: project, name: "Test" }];
    const { queryClient } = renderShell(project, "/tasks");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    await within(nav).findByRole("link", { name: /^Messages\s*2$/u });

    reshape = (snapshot) => ({ ...snapshot, sections: { ...snapshot.sections, todos: false } });
    await act(() => queryClient.refetchQueries({ queryKey: snapshotQuery(project).queryKey }));

    expect(await within(nav).findByRole("link", { name: "Messages" })).toBeTruthy();
    expect(within(nav).queryByRole("link", { name: /^Messages\s*2$/u })).toBeNull();
  });

  it("gives a phone no Messages tab while the todos are off", async () => {
    stubMatchMedia(true);
    reshape = (snapshot) => ({ ...snapshot, sections: { ...snapshot.sections, todos: false } });
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/tasks");
    const tabs = await screen.findByRole("navigation", { name: "Sections" });
    await within(tabs).findByRole("link", { name: /^Tasks/u });
    expect(within(tabs).queryByRole("link", { name: /^Messages/u })).toBeNull();
    expect(within(tabs).getAllByRole("link")).toHaveLength(2);
  });

  it("raises the main session-offline banner while no process holds the main session, linking the home from any other page", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    mainBound = false;
    renderShell("/test/workspace", "/tasks");
    const banner = await screen.findByRole("alert");
    expect(banner.textContent).toContain("Lead is offline");
    expect(within(banner).getByRole("link", { name: "Open Lead" }).getAttribute("href")).toBe(
      withProject("/", "/test/workspace"),
    );
  });

  it("on the home, the offline banner has no link to the page it is on", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    mainBound = false;
    renderShell("/test/workspace", "/");
    const banner = await screen.findByRole("alert");
    expect(banner.textContent).toContain("Lead is offline");
    expect(within(banner).queryByRole("link")).toBeNull();
  });

  it("marks the home current on `/` and on the main session's own session chat", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    for (const path of ["/", "/sessions/Ada"]) {
      renderShell("/test/workspace", path);
      await screen.findByRole("navigation", { name: "Primary" });
      await waitFor(() =>
        expect(screen.getByRole("link", { name: /^Lead, Ada/u }).getAttribute("aria-current")).toBe(
          "page",
        ),
      );
      cleanup();
    }
  });

  it("leaves the home alone on another session's chat", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/sessions/w1");
    const home = await screen.findByRole("link", { name: /^Lead, Ada/u });
    expect(home.getAttribute("aria-current")).toBe(null);
  });

  it("on another session's chat marks Sessions and names the session under it, the page current there", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/sessions/w1");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    const child = await within(nav).findByRole("link", { name: "w1" });
    expect(child.getAttribute("href")).toBe(withProject("/sessions/w1", "/test/workspace"));
    expect(child.getAttribute("aria-current")).toBe("page");
    const sessions = within(nav).getByRole("link", { name: /^Tasks/u });
    expect(sessions.hasAttribute("data-active")).toBe(true);
    // The child holds the fill: the item says so by `data-child-current`, the attribute its fill rule reads.
    expect(sessions.hasAttribute("data-child-current")).toBe(true);
    expect(sessions.getAttribute("aria-current")).toBe(null);
    // The child sits under the Sessions item, indented, not as a page of its own.
    expect(sessions.closest("li")?.contains(child)).toBe(true);
  });

  it("keeps the rail on a chat whose address has a malformed escape, naming the session as typed", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/sessions/%ZZ");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    expect(await within(nav).findByRole("link", { name: "%ZZ" })).toBeTruthy();
    expect(screen.getByText("the page")).toBeTruthy();
  });

  it("on the main session's own chat names no session under Sessions", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/sessions/Ada");
    const nav = await screen.findByRole("navigation", { name: "Primary" });
    await waitFor(() =>
      expect(screen.getByRole("link", { name: /^Lead, Ada/u }).getAttribute("aria-current")).toBe(
        "page",
      ),
    );
    expect(within(nav).queryByRole("link", { name: "Ada" })).toBeNull();
    expect(
      within(nav)
        .getByRole("link", { name: /^Tasks/u })
        .hasAttribute("data-active"),
    ).toBe(false);
  });

  it("closes the rail after a link is taken on a narrow viewport", async () => {
    stubMatchMedia(true);
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    const user = userEvent.setup();
    renderShell("/test/workspace");
    expect(await screen.findByText("the page")).toBeTruthy();
    await user.click(
      within(screen.getByRole("navigation", { name: "Sections" })).getByRole("button", {
        name: "More",
      }),
    );
    const sheet = await screen.findByRole("dialog");
    await user.click(within(sheet).getByRole("link", { name: /^Tasks/u }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("dismisses More and restores its focus when the current page is selected", async () => {
    stubMatchMedia(true);
    const project = "/test/workspace";
    const path = withProject("/tasks", project);
    workspaces = [{ key: project, name: "Test" }];
    const user = userEvent.setup();
    const { router } = renderShell(project, path);
    await screen.findByText("the page");
    const more = within(screen.getByRole("navigation", { name: "Sections" })).getByRole("button", {
      name: "More",
    });
    await user.click(more);
    const sheet = await screen.findByRole("dialog");
    const tasks = within(sheet).getByRole("link", { name: /^Tasks/u });
    expect(tasks.getAttribute("aria-current")).toBe("page");
    tasks.focus();
    await user.keyboard("{Enter}");

    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(document.activeElement).toBe(more);
    });
    expect(router.state.location.href).toBe(path);
  });

  it("goes to the settings page from the rail", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    const user = userEvent.setup();
    renderShell("/test/workspace", "/tasks");
    expect(await screen.findByText("the page")).toBeTruthy();
    const link = within(screen.getByRole("navigation", { name: "Primary" })).getByRole("link", {
      name: "Settings",
    });
    expect(link.getAttribute("aria-current")).toBeNull();
    await user.click(link);
    await waitFor(() => expect(link.getAttribute("aria-current")).toBe("page"));
  });

  it("goes to the settings page on ⌘, from any page", async () => {
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    const user = userEvent.setup();
    renderShell("/test/workspace", "/tasks");
    expect(await screen.findByText("the page")).toBeTruthy();
    const link = within(screen.getByRole("navigation", { name: "Primary" })).getByRole("link", {
      name: "Settings",
    });
    await user.keyboard("{Meta>},{/Meta}");
    await waitFor(() => expect(link.getAttribute("aria-current")).toBe("page"));
  });

  it("gives a phone tabs along the bottom: the main session, sessions and messages with their counts, then More", async () => {
    stubMatchMedia(true);
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/messages");
    const tabs = await screen.findByRole("navigation", { name: "Sections" });
    expect(await within(tabs).findByRole("link", { name: /^Lead, Working$/u })).toBeTruthy();
    expect(within(tabs).queryByRole("link", { name: "Tickets" })).toBeNull();
    const inbox = await within(tabs).findByRole("link", { name: /^Messages, 2$/u });
    expect(inbox.getAttribute("aria-current")).toBe("page");
    const tasks = await within(tabs).findByRole("link", {
      name: /^Tasks, 1 running · 1 agent needs attention$/u,
    });
    // The attention count on the icon takes precedence over the running count.
    expect(within(tasks).getByText("1").getAttribute("data-tone")).toBe("destructive");
    // The connection is a state, not a page: it is said at the foot of the rail's sheet, not in a tab.
    expect(within(tabs).queryByText(/Connected|Not answering/u)).toBeNull();
    // The one tab that is no page: More, which opens the rail's sheet with the other pages.
    const more = within(tabs).getByRole("button");
    expect(more.textContent).toBe("More");
    await userEvent.setup().click(more);
    const sheet = await screen.findByRole("dialog");
    expect(within(sheet).getByRole("link", { name: /^Roles & jobs/u })).toBeTruthy();
    expect(more.getAttribute("aria-expanded")).toBe("true");
  });

  it.each([0, 2])("on a phone shows the attention badge with %d running", async (running) => {
    stubMatchMedia(true);
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    reshape = (snapshot) => ({
      ...snapshot,
      table: {
        ...snapshot.table,
        subjects:
          running === 0
            ? snapshot.table.subjects.filter((subject) => subject.session === "Bob")
            : [
                ...snapshot.table.subjects,
                {
                  ...snapshot.table.subjects[0],
                  closed: null,
                  id: "N",
                  session: "Cy",
                  slug: "new-one",
                },
              ],
      },
    });
    renderShell("/test/workspace", "/tasks");
    const tabs = await screen.findByRole("navigation", { name: "Sections" });
    const tasks = await within(tabs).findByRole("link", {
      name: `Tasks, ${running === 0 ? "" : `${running} running · `}1 agent needs attention`,
    });
    expect(within(tasks).getByText("1").getAttribute("data-tone")).toBe("destructive");
  });

  it("on a phone, More carries a warn dot and says so while overlordd is not answering", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    stubMatchMedia(true);
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    try {
      renderShell("/test/workspace", "/messages");
      const tabs = await screen.findByRole("navigation", { name: "Sections" });
      const more = within(tabs).getByRole("button");
      expect(more.textContent).toBe("More");
      expect(more.querySelector(".bg-warn-core")).toBeNull();
      act(() => FakeEventSource.last().fail(true));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(DOWN_AFTER_MS + 1000);
      });
      expect(more.querySelector(".bg-warn-core")).not.toBeNull();
      expect(more.textContent).toBe("More, overlord isn't answering");
    } finally {
      vi.useRealTimers();
    }
  });

  it("on a phone, another session's chat lights the Sessions tab, current as the place it holds, not the page", async () => {
    stubMatchMedia(true);
    workspaces = [{ key: "/test/workspace", name: "Test" }];
    renderShell("/test/workspace", "/sessions/w1");
    const tabs = await screen.findByRole("navigation", { name: "Sections" });
    const sessions = await within(tabs).findByRole("link", { name: /^Tasks/u });
    await waitFor(() => expect(sessions.hasAttribute("data-active")).toBe(true));
    expect(sessions.getAttribute("aria-current")).toBe("true");
  });

  it("says no workspace exists for an unknown project, lists the others and links the setup", async () => {
    workspaces = [
      { key: "/other", name: "Other" },
      { key: "/plain", name: null },
    ];
    renderShell("/perso/workspace");
    const empty = await screen.findByRole("region", {
      name: /No workspace exists for \/perso\/workspace/u,
    });
    expect(screen.queryByText("the page")).toBeNull();
    expect(within(empty).getByRole("link", { name: "Other" }).getAttribute("href")).toBe(
      withProject("/", "/other"),
    );
    expect(within(empty).getByRole("link", { name: "/plain" }).getAttribute("href")).toBe(
      withProject("/", "/plain"),
    );
    expect(
      within(empty).getByRole("link", { name: "Set up /perso/workspace" }).getAttribute("href"),
    ).toBe(withProject("/setup", "/perso/workspace"));
    expect(within(empty).queryByText(/overlord create/u)).toBeNull();
  });

  it("with no workspace at all, links the setup alone", async () => {
    workspaces = [];
    renderShell("/perso/workspace");
    const empty = await screen.findByRole("region", {
      name: /No workspace exists for \/perso\/workspace/u,
    });
    expect(
      within(empty)
        .getAllByRole("link")
        .map((l) => l.textContent),
    ).toEqual(["Set up /perso/workspace"]);
  });

  it("draws the setup page itself for a project with no workspace", async () => {
    workspaces = [];
    renderShell("/perso/workspace", "/", true);
    expect(await screen.findByText("the page")).toBeTruthy();
  });
});
