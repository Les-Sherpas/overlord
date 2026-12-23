import type { SchedulesList, Snapshot, UserSchedule } from "@overlord/api/client/types.gen";
import { modelsQuery } from "@overlord/api/models";
import { schedulesQuery } from "@overlord/api/schedules";
import { snapshotQuery } from "@overlord/api/snapshot";
import { type Call, type Routes, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import {
  explained,
  scheduleRun,
  schedulesList,
  userSchedule,
} from "@overlord/api/testing/schedules";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { View } from "@overlord/core/table/view";
import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { DockFrame } from "@/features/dock/Dock";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { usePanelSearch } from "@/features/table/panelRoute";
import { closeOfTab } from "@/test/dockTabs";
import { stubPaneWidth } from "@/test/paneWidth";
import { SCHEDULES_VIEW, type SchedulePanelRoute, SchedulesPage } from "./SchedulesPage";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const PROJECT = "/test/workspace";
/** The clock the route hands the page: 2027-01-15T08:00:30Z, the age step it reads at. */
const NOW = 1_800_000_030_000;

function cron(over: object) {
  return {
    action: "scout.scan",
    args: {},
    created: "2027-01-15T08:00:00Z",
    enabled: true,
    last_run: null,
    last_status: null,
    next_run: null,
    updated: "2027-01-15T08:00:00Z",
    ...over,
  };
}

const SYSTEM = [
  cron({
    last_run: "2027-01-15T07:00:30Z",
    last_status: "ok",
    name: "scout-scan:slack",
    next_run: "2027-01-15T09:00:30Z",
    schedule: "0 * * * *",
  }),
  cron({
    enabled: false,
    last_run: "2027-01-15T07:30:30Z",
    last_status: "error",
    name: "digest",
    next_run: "2027-01-16T09:30:00Z",
    schedule: "30 9 * * 1-5",
  }),
  cron({ name: "boot", schedule: "@reboot" }),
];

const DIGEST = userSchedule({
  last_run: "2027-01-15T07:00:00Z",
  name: "morning-digest",
  next_run: "2027-01-15T08:00:00Z",
  runs: [
    scheduleRun({
      at: "2027-01-15T07:00:00Z",
      id: 1,
      session: "worker-3",
      ticket: "morning-digest-20270115-0800",
    }),
  ],
  title: "Morning digest",
});
const PAUSED = userSchedule({ enabled: false, name: "weekly", title: "Weekly report" });
const PROPOSAL = userSchedule({
  enabled: false,
  name: "cleanup",
  proposed_by: "worker-9",
  title: "Clean stale branches",
});

function snapshotWith(crons: readonly object[] | null): Snapshot {
  return snapshotOf({ ...fixture, crons });
}

type Setup = {
  readonly schedules?: readonly UserSchedule[];
  readonly live?: boolean;
  readonly error?: string | null;
  readonly shown?: string | null;
  readonly crons?: readonly object[] | null;
  readonly initial?: View;
};

function SnapshotReader() {
  useQuery(snapshotQuery(PROJECT));
  return null;
}

/** The page with its view and its open row held in state, as the route holds them in the URL. */
function Harness({
  crons,
  schedules,
  live,
  error,
  shown: open,
  initial,
  routePanel,
}: Setup & { readonly routePanel?: SchedulePanelRoute }) {
  const [view, setView] = useState(initial ?? SCHEDULES_VIEW);
  const [shown, show] = useState<string | null>(open ?? null);
  const mine = useQuery({ ...schedulesQuery(PROJECT), enabled: live === true });
  return (
    <SchedulesPage
      hrefOf={() => "#"}
      mine={{
        error: error ?? null,
        retry: vi.fn(),
        roles: schedulesList([]).roles,
        schedules: mine.data?.schedules ?? schedules ?? [],
      }}
      now={NOW}
      onView={setView}
      open={vi.fn()}
      panel={routePanel ?? { hrefOf: (id) => `/schedules?schedule=${id}`, show, shown }}
      project={PROJECT}
      snapshot={snapshotWith(crons === undefined ? SYSTEM : crons)}
      view={view}
    />
  );
}

const MODELS = {
  efforts: { "mimic/claude-haiku-5-5": ["steady", "deliberate"], "example/plain": [] },
  models: ["mimic/claude-haiku-5-5", "example/plain"],
  no_tool_choice: [],
};

function serveSchedules(routes: Routes = {}): Call[] {
  window.localStorage.clear();
  const calls = serve({
    "GET /api/models": () => MODELS,
    "DELETE /api/schedules/:name": ({ params }) => ({ removed: params.name }),
    "POST /api/schedules": ({ body }) => ({ ...DIGEST, ...(body as object), name: "new-one" }),
    "POST /api/schedules/:name/pause": () => PAUSED,
    "POST /api/schedules/:name/resume": () => DIGEST,
    "POST /api/schedules/:name/run": () => ({ job: "j1", schedule: DIGEST }),
    "POST /api/schedules/explain": ({ body }) =>
      explained(
        "0 9 * * 1-5",
        "at 09:00, Monday to Friday",
        (body as { text: string }).text.includes("*") ? "cron" : "model",
      ),
    ...routes,
  });
  return calls;
}

function renderSchedules(setup: Setup = {}, routes?: Routes, client = new QueryClient()): Call[] {
  const calls = serveSchedules(routes);
  render(
    <QueryClientProvider client={client}>
      <SidebarProvider>
        <Harness {...setup} />
      </SidebarProvider>
    </QueryClientProvider>,
  );
  return calls;
}

function MeasuredPage(props: Setup) {
  const panel = usePanelSearch("schedule");
  return useDock().frameWidth === null ? null : <Harness {...props} routePanel={panel} />;
}

async function renderDockedSchedules(setup: Setup, routes?: Routes) {
  stubPaneWidth(1440);
  const calls = serveSchedules({
    "GET /api/plugins": () => ({ ...REFERENCE_VIEW, plugins: [] }),
    "GET /api/snapshot": () => fixture,
    ...routes,
  });
  const router = createRouter({
    history: createMemoryHistory({
      initialEntries: [setup.shown ? `/?schedule=${encodeURIComponent(setup.shown)}` : "/"],
    }),
    routeTree: createRootRoute({
      component: () => (
        <DockProvider main={null} project={PROJECT}>
          <DockFrame>
            <MeasuredPage {...setup} />
          </DockFrame>
        </DockProvider>
      ),
    }),
  });
  await router.load();
  const client = new QueryClient();
  render(
    <QueryClientProvider client={client}>
      <TooltipProvider delay={0}>
        <SidebarProvider>
          <RouterProvider router={router} />
        </SidebarProvider>
      </TooltipProvider>
    </QueryClientProvider>,
  );
  return { calls, client, router };
}

function table(): HTMLElement {
  return screen.getByRole("table", { name: "Schedules" });
}

/** A row of the table, by the text that names it. */
function row(name: string): HTMLElement {
  const found = within(table()).getByText(name).closest("tr");
  if (found === null) {
    throw new Error(`${name} has no row`);
  }
  return found;
}

function holdResponse<T = UserSchedule>() {
  let finish: (value: T) => void = () => {
    throw new Error("Response was not deferred");
  };
  // The test lib predates Promise.withResolvers.
  const pending = new Promise<T>((resolve) => {
    finish = resolve;
  });
  return { finish, pending };
}

describe("the Schedules page", () => {
  it("keeps the system rows as they were: in words, on or off, when next, how they last ended", () => {
    renderSchedules({ initial: { ...SCHEDULES_VIEW, group: null } });
    const slack = row("scout-scan:slack");
    expect(slack.textContent).toContain("Every hour");
    expect(slack.textContent).toContain("on");
    expect(slack.textContent).toContain("in 1h");
    expect(slack.textContent).toContain("ok 1h ago");
    expect(slack.textContent).toContain("queues scout.scan");
    const digest = row("digest");
    expect(digest.textContent).toContain("Every weekday at 09:30");
    expect(digest.textContent).toContain("paused");
    expect(within(digest).getByText("error 30m ago").className).toContain("text-destructive");
    expect(within(row("boot")).getByText("@reboot").tagName).toBe("CODE");
  });

  it("groups Yours before System, each folding on its header, user rows by title and system rows by name", async () => {
    renderSchedules({ schedules: [DIGEST, PAUSED] });
    const rows = within(table());
    const heads = rows
      .getAllByRole("button", { name: /^(Yours|System)\s*\d+$/u })
      .map((b) => b.textContent);
    expect(heads).toEqual(["Yours2", "System3"]);
    expect(rows.getByText("Morning digest")).toBeTruthy();
    await userEvent.click(rows.getByRole("button", { name: /^System\s*3$/u }));
    expect(rows.queryByText("scout-scan:slack")).toBeNull();
    expect(rows.getByText("Weekly report")).toBeTruthy();
  });

  it("tags each user schedule on, paused or to enable, and says what it does", () => {
    renderSchedules({
      initial: { ...SCHEDULES_VIEW, group: null },
      schedules: [DIGEST, PAUSED, PROPOSAL],
    });
    expect(row("Morning digest").textContent).toContain("on");
    expect(row("Weekly report").textContent).toContain("paused");
    const proposal = row("Clean stale branches");
    expect(proposal.textContent).toContain("to enable");
    expect(proposal.textContent).toContain("documentalist");
    expect(row("Morning digest").textContent).toContain("morning-digest-20270115-0800");
  });

  it("draws a failed system run and an agent's proposal as attention rows", () => {
    renderSchedules({ schedules: [PROPOSAL] });
    expect(row("digest").className).toContain("destructive");
    expect(row("Clean stale branches").className).toContain("info");
    expect(row("scout-scan:slack").className).not.toMatch(/destructive|info/u);
  });

  it("on a phone, keeps next run and last run on the line under the name", () => {
    vi.stubGlobal("innerWidth", 390);
    renderSchedules({ schedules: [DIGEST] });
    const slack = row("scout-scan:slack");
    expect(slack.textContent).toContain("next in 1h");
    expect(slack.textContent).toContain("last run ok 1h ago");
    vi.unstubAllGlobals();
  });

  it("says nothing of yours runs yet, with the way to add one, above the System rows", async () => {
    renderSchedules();
    expect(screen.getByText("Nothing of yours runs on a timer yet.")).toBeTruthy();
    expect(screen.getByText(/every weekday at 9:00/u)).toBeTruthy();
    expect(screen.getAllByRole("button", { name: /Add schedule/u }).length).toBeGreaterThan(0);
    expect(row("scout-scan:slack")).toBeTruthy();
  });

  it("says so, with an Add schedule button, when there is no row at all", () => {
    renderSchedules({ crons: null });
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.getByText("No schedules")).toBeTruthy();
    expect(screen.getAllByRole("button", { name: /Add schedule/u }).length).toBeGreaterThan(0);
  });

  it("names why the user's schedules could not be read, with Retry, and still draws the system rows", () => {
    renderSchedules({ error: "database is locked" });
    expect(screen.getByRole("alert").textContent).toContain("Your schedules could not be read");
    expect(screen.getByRole("alert").textContent).toContain("database is locked");
    expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
    expect(row("scout-scan:slack")).toBeTruthy();
  });
});

describe("a user schedule's panel", () => {
  it("opens the existing schedule's values from its row actions menu", async () => {
    const user = userEvent.setup();
    renderSchedules({ schedules: [DIGEST, PAUSED] });
    await user.click(
      within(row(DIGEST.title)).getByRole("button", { name: `Actions for ${DIGEST.title}` }),
    );
    await user.click(await screen.findByRole("menuitem", { name: "Edit…" }));
    const panel = await screen.findByRole("region", { name: DIGEST.title });
    expect(within(panel).getByLabelText("Title")).toHaveProperty("value", DIGEST.title);
    expect(within(panel).getByLabelText("Prompt")).toHaveProperty("value", DIGEST.prompt);
    expect(within(panel).getByLabelText("When")).toHaveProperty("value", DIGEST.schedule);
  });

  it("keeps edits on open dock tabs and drops a draft when its tab closes", async () => {
    const user = userEvent.setup();
    await renderDockedSchedules({ schedules: [DIGEST, PAUSED], shown: "user:morning-digest" });
    const first = await screen.findByRole("tabpanel", { name: DIGEST.title });
    await user.click(within(first).getByRole("button", { name: "Edit" }));
    await user.type(within(first).getByLabelText("Title"), " draft");

    await user.click(within(row(PAUSED.title)).getByRole("link", { name: PAUSED.title }));
    const second = await screen.findByRole("tabpanel", { name: PAUSED.title });
    await user.click(within(second).getByRole("button", { name: "Edit" }));
    await user.type(within(second).getByLabelText("Title"), " notes");

    await user.click(screen.getByRole("tab", { name: DIGEST.title }));
    expect(within(first).getByLabelText("Title")).toHaveProperty("value", `${DIGEST.title} draft`);
    await user.click(screen.getByRole("tab", { name: PAUSED.title }));
    expect(within(second).getByLabelText("Title")).toHaveProperty("value", `${PAUSED.title} notes`);

    await user.click(await closeOfTab(DIGEST.title, `Close ${DIGEST.title} (Delete)`));
    await user.click(within(row(DIGEST.title)).getByRole("link", { name: DIGEST.title }));
    const reopened = await screen.findByRole("tabpanel", { name: DIGEST.title });
    await user.click(within(reopened).getByRole("button", { name: "Edit" }));
    expect(within(reopened).getByLabelText("Title")).toHaveProperty("value", DIGEST.title);
  });

  it("keeps an unconfirmed model change and blocks Save when returning to its dock tab", async () => {
    const user = userEvent.setup();
    const model = "mimic/claude-haiku-5-5:steady";
    const { calls } = await renderDockedSchedules({
      schedules: [{ ...DIGEST, model }, PAUSED],
      shown: "user:morning-digest",
    });
    let panel = await screen.findByRole("tabpanel", { name: DIGEST.title });
    await user.click(within(panel).getByRole("button", { name: "Edit" }));
    const choosePlain = async () => {
      await user.click(within(panel).getByRole("combobox", { name: "Model" }));
      await user.click(await screen.findByRole("option", { name: /example\/plain/u }));
    };

    await user.click(within(panel).getByRole("button", { name: "Explain" }));
    const save = within(panel).getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    await choosePlain();
    expect(save).toHaveProperty("disabled", true);

    await user.click(within(row(PAUSED.title)).getByRole("link", { name: PAUSED.title }));
    await screen.findByRole("tabpanel", { name: PAUSED.title });
    await user.click(screen.getByRole("tab", { name: DIGEST.title }));

    panel = await screen.findByRole("tabpanel", { name: DIGEST.title });
    expect(within(panel).getByRole("combobox", { name: "Model" })).toHaveProperty(
      "title",
      "example/plain",
    );
    expect(within(panel).getByText("Effort “steady” is unavailable for this model.")).toBeTruthy();
    expect(within(panel).getByText("Finish choosing the model and effort.")).toBeTruthy();
    expect(within(panel).getByRole("button", { name: "Save" })).toHaveProperty("disabled", true);
    await user.click(within(panel).getByLabelText("Title"));
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(calls.some((call) => call.method === "PUT")).toBe(false);

    await user.click(within(panel).getByRole("button", { name: "Cancel model change" }));
    expect(within(panel).getByRole("button", { name: "Save" })).toHaveProperty("disabled", false);

    await choosePlain();
    await user.click(screen.getByRole("tab", { name: PAUSED.title }));
    await user.click(await closeOfTab(DIGEST.title, `Close ${DIGEST.title} (Delete)`));
    await user.click(within(row(DIGEST.title)).getByRole("link", { name: DIGEST.title }));
    panel = await screen.findByRole("tabpanel", { name: DIGEST.title });
    await user.click(within(panel).getByRole("button", { name: "Edit" }));
    expect(within(panel).queryByRole("button", { name: "Cancel model change" })).toBeNull();
    expect(within(panel).getByRole("combobox", { name: "Model" })).toHaveProperty(
      "title",
      "mimic/claude-haiku-5-5",
    );
  });

  it("closes a live schedule's editor when a delayed deletion reaches the list", async () => {
    const user = userEvent.setup();
    const refresh = holdResponse<SchedulesList>();
    let deleted = false;
    const { calls } = await renderDockedSchedules(
      { live: true },
      {
        "DELETE /api/schedules/:name": ({ params }) => {
          deleted = true;
          return { removed: params.name };
        },
        "GET /api/schedules": () => (deleted ? refresh.pending : schedulesList([DIGEST])),
      },
    );
    await screen.findByRole("link", { name: DIGEST.title });
    const actions = within(row(DIGEST.title)).getByRole("button", {
      name: `Actions for ${DIGEST.title}`,
    });
    await user.click(actions);
    await user.click(await screen.findByRole("menuitem", { name: "Edit…" }));
    const panel = await screen.findByRole("tabpanel", { name: DIGEST.title });
    await user.type(within(panel).getByLabelText("Title"), " draft");

    await user.click(actions);
    await user.click(await screen.findByRole("menuitem", { name: "Delete…" }));
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    await waitFor(() => expect(calls.some((call) => call.method === "DELETE")).toBe(true));
    expect(within(panel).getByLabelText("Title")).toHaveProperty("value", `${DIGEST.title} draft`);

    refresh.finish(schedulesList([]));
    await waitFor(() => expect(within(table()).queryByText(DIGEST.title)).toBeNull());
    await waitFor(() => expect(screen.queryByRole("tab", { name: DIGEST.title })).toBeNull());
    expect(screen.queryByLabelText("Title")).toBeNull();
  });

  it("keeps a removed stored effort when saving the title after canceling a model change", async () => {
    const user = userEvent.setup();
    const model = "mimic/claude-haiku-5-5:retired";
    const schedule = { ...DIGEST, model };
    const calls = renderSchedules(
      { schedules: [schedule], shown: "user:morning-digest" },
      { "PUT /api/schedules/:name": () => ({ ...schedule, title: `${DIGEST.title} revised` }) },
    );
    await user.click(screen.getByRole("button", { name: "Edit" }));
    expect(await screen.findByText("Effort “retired” is unavailable for this model.")).toBeTruthy();
    await user.type(screen.getByLabelText("Title"), " revised");
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    await user.click(screen.getByRole("combobox", { name: "Model" }));
    await user.click(await screen.findByRole("option", { name: /example\/plain/u }));
    expect(save).toHaveProperty("disabled", true);
    await user.click(screen.getByLabelText("Title"));
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(calls.some((call) => call.method === "PUT")).toBe(false);

    await user.click(screen.getByRole("button", { name: "Cancel model change" }));
    await user.click(save);
    await waitFor(() =>
      expect(calls.find((call) => call.method === "PUT")?.body).toMatchObject({
        model,
        title: `${DIGEST.title} revised`,
      }),
    );
  });

  it("keeps a newer edit when an older save succeeds", async () => {
    const user = userEvent.setup();
    const { finish, pending } = holdResponse();
    const calls = renderSchedules(
      { schedules: [DIGEST], shown: "user:morning-digest" },
      { "PUT /api/schedules/:name": () => pending },
    );
    await user.click(screen.getByRole("button", { name: "Edit" }));
    await user.type(screen.getByLabelText("Title"), " first");
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save.hasAttribute("disabled")).toBe(false));
    await user.click(save);
    await waitFor(() =>
      expect(calls.find((call) => call.method === "PUT")?.body).toMatchObject({
        title: `${DIGEST.title} first`,
      }),
    );

    await user.type(screen.getByLabelText("Title"), " and second");
    finish({ ...DIGEST, title: `${DIGEST.title} first` });
    await screen.findByRole("button", { name: "Save" });
    expect(screen.getByLabelText("Title")).toHaveProperty(
      "value",
      `${DIGEST.title} first and second`,
    );
  });

  it("keeps a model change started while an earlier save was in flight", async () => {
    const user = userEvent.setup();
    const { finish, pending } = holdResponse();
    const schedule = { ...DIGEST, model: "mimic/claude-haiku-5-5:steady" };
    const calls = renderSchedules(
      { schedules: [schedule], shown: "user:morning-digest" },
      { "PUT /api/schedules/:name": () => pending },
    );
    await user.click(screen.getByRole("button", { name: "Edit" }));
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    await user.click(save);
    await waitFor(() => expect(calls.some((call) => call.method === "PUT")).toBe(true));

    await user.click(screen.getByRole("combobox", { name: "Model" }));
    await user.click(await screen.findByRole("option", { name: /example\/plain/u }));
    finish(schedule);
    const saved = await screen.findByRole("button", { name: "Save" });
    expect(saved).toHaveProperty("disabled", true);
    await user.click(screen.getByRole("button", { name: "Cancel model change" }));
    expect(saved).toHaveProperty("disabled", false);
  });

  it("does not interrupt the active editor when another tab finishes saving", async () => {
    const user = userEvent.setup();
    const { finish, pending } = holdResponse();
    const { calls, client } = await renderDockedSchedules(
      { schedules: [DIGEST, PAUSED], shown: "user:morning-digest" },
      { "PUT /api/schedules/:name": () => pending },
    );
    const first = await screen.findByRole("tabpanel", { name: DIGEST.title });
    await user.click(within(first).getByRole("button", { name: "Edit" }));
    await user.click(within(first).getByRole("button", { name: "Explain" }));
    const save = within(first).getByRole("button", { name: "Save" });
    await waitFor(() => expect(save.hasAttribute("disabled")).toBe(false));
    await user.click(save);
    await waitFor(() => expect(calls.some((call) => call.method === "PUT")).toBe(true));

    await user.click(within(row(PAUSED.title)).getByRole("link", { name: PAUSED.title }));
    const second = await screen.findByRole("tabpanel", { name: PAUSED.title });
    await user.click(within(second).getByRole("button", { name: "Edit" }));
    await user.type(within(second).getByLabelText("Title"), " notes");

    await act(async () => {
      finish(DIGEST);
      await waitFor(() => expect(client.isMutating()).toBe(0));
    });
    expect(screen.getByRole("tab", { name: PAUSED.title }).getAttribute("aria-selected")).toBe(
      "true",
    );
    await user.click(screen.getByRole("tab", { name: DIGEST.title }));
    expect(await within(first).findByRole("button", { name: "Edit" })).toBeTruthy();
    await user.click(screen.getByRole("tab", { name: PAUSED.title }));
    expect(within(second).getByLabelText("Title")).toHaveProperty("value", `${PAUSED.title} notes`);
  });

  it("shows when it runs, what it does and its runs with their ticket and session", () => {
    renderSchedules({ schedules: [DIGEST], shown: "user:morning-digest" });
    const panel = screen.getByRole("region", { name: "Morning digest" });
    expect(panel.textContent).toContain("Europe/Paris");
    expect(panel.textContent).toContain("default model (mimic/claude-haiku-5-5)");
    expect(within(panel).getByRole("link", { name: "morning-digest-20270115-0800" })).toBeTruthy();
    expect(within(panel).getByRole("link", { name: "worker-3" })).toBeTruthy();
  });

  it("runs, pauses and deletes through the schedule's own writes, deleting only once confirmed", async () => {
    const calls = renderSchedules({ schedules: [DIGEST], shown: "user:morning-digest" });
    const panel = screen.getByRole("region", { name: "Morning digest" });
    await userEvent.click(within(panel).getByRole("button", { name: /Run now/u }));
    await waitFor(() =>
      expect(calls.map((c) => `${c.method} ${c.path}`)).toContain(
        "POST /api/schedules/morning-digest/run",
      ),
    );
    await userEvent.click(within(panel).getByRole("button", { name: "Pause" }));
    await waitFor(() =>
      expect(calls.map((c) => `${c.method} ${c.path}`)).toContain(
        "POST /api/schedules/morning-digest/pause",
      ),
    );
    await userEvent.click(within(panel).getByRole("button", { name: "Delete" }));
    expect(calls.some((c) => c.method === "DELETE")).toBe(false);
    await userEvent.click(await screen.findByRole("button", { name: "Delete" }));
    await waitFor(() =>
      expect(calls.map((c) => `${c.method} ${c.path}`)).toContain(
        "DELETE /api/schedules/morning-digest",
      ),
    );
  });

  it("offers Enable first for an agent's proposal, and no Run now until it is on", async () => {
    const calls = renderSchedules({ schedules: [PROPOSAL], shown: "user:cleanup" });
    const panel = screen.getByRole("region", { name: "Clean stale branches" });
    expect(panel.textContent).toContain("Proposed by worker-9 — paused until you enable it.");
    expect(
      within(panel)
        .getByRole("button", { name: /Run now/u })
        .hasAttribute("disabled"),
    ).toBe(true);
    await userEvent.click(within(panel).getByRole("button", { name: "Enable" }));
    await waitFor(() =>
      expect(calls.map((c) => `${c.method} ${c.path}`)).toContain(
        "POST /api/schedules/cleanup/resume",
      ),
    );
  });
});

describe("a system row's panel", () => {
  it("is read-only and points to Settings → Schedules, where it is switched and edited", () => {
    renderSchedules({ shown: "system:scout-scan:slack" });
    const panel = screen.getByRole("region", { name: "scout-scan:slack" });
    expect(panel.textContent).toContain("queues scout.scan");
    expect(within(panel).queryByRole("button", { name: "Delete" })).toBeNull();
    expect(
      within(panel).getByRole("link", { name: /Change it in Settings → Schedules/u }),
    ).toBeTruthy();
  });
});

describe("the new schedule form", () => {
  async function fill(user: ReturnType<typeof userEvent.setup>) {
    await user.type(screen.getByLabelText("Title"), "Digest");
    await user.type(screen.getByLabelText("Prompt"), "Summarise the merges.");
    await user.type(screen.getByLabelText("When"), "every weekday at 9am");
  }

  async function submit(user: ReturnType<typeof userEvent.setup>, container: HTMLElement) {
    await user.click(within(container).getByRole("button", { name: "Explain" }));
    const save = within(container).getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    await user.click(save);
  }

  it("keeps Save off until the preview matches the text, and again once the text changes", async () => {
    const user = userEvent.setup();
    renderSchedules({ shown: "new" });
    const save = screen.getByRole("button", { name: "Save" });
    await fill(user);
    expect(save.hasAttribute("disabled")).toBe(true);
    await user.click(screen.getByRole("button", { name: "Explain" }));
    expect(await screen.findByText("At 09:00, Monday to Friday")).toBeTruthy();
    await waitFor(() => expect(save.hasAttribute("disabled")).toBe(false));
    await user.type(screen.getByLabelText("When"), " or 10");
    expect(screen.getByText("Changed — explain again.")).toBeTruthy();
    expect(save.hasAttribute("disabled")).toBe(true);
  });

  it("saves the cron overlordd read, never the words", async () => {
    const user = userEvent.setup();
    const calls = renderSchedules({ shown: "new" });
    await fill(user);
    await user.click(screen.getByRole("button", { name: "Explain" }));
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(false),
    );
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(calls.some((c) => c.method === "POST" && c.path === "/api/schedules")).toBe(true),
    );
    const save = calls.find((c) => c.method === "POST" && c.path === "/api/schedules");
    expect(save?.body).toMatchObject({
      enabled: true,
      model: null,
      profile: "worker",
      repo: null,
      schedule: "0 9 * * 1-5",
      title: "Digest",
    });
  });

  it("blocks a removed draft effort even when its label becomes a literal model ID", async () => {
    const user = userEvent.setup();
    const client = new QueryClient();
    let catalog = MODELS;
    const calls = renderSchedules({ shown: "new" }, { "GET /api/models": () => catalog }, client);
    await fill(user);
    await user.click(screen.getByRole("combobox", { name: "Model" }));
    await user.click(await screen.findByRole("option", { name: /mimic\/claude-haiku-5-5/u }));
    await user.click(screen.getByRole("combobox", { name: "Effort" }));
    await user.click(await screen.findByRole("option", { name: "steady" }));
    expect(
      within(screen.getByRole("combobox", { name: "Effort" })).getByText("steady"),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    expect(
      within(screen.getByRole("combobox", { name: "Effort" })).getByText("steady"),
    ).toBeTruthy();
    catalog = {
      ...MODELS,
      efforts: { ...MODELS.efforts, "mimic/claude-haiku-5-5": ["deliberate"] },
      models: [...MODELS.models, "mimic/claude-haiku-5-5:steady"],
    };
    await act(async () => {
      await client.invalidateQueries({ queryKey: modelsQuery.queryKey });
    });
    expect(await screen.findByText("Effort “steady” is unavailable for this model.")).toBeTruthy();
    await user.click(screen.getByLabelText("Title"));
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(save).toHaveProperty("disabled", true);
    const form = save.closest("form");
    if (form === null) {
      throw new Error("Schedule editor unmounted instead of blocking save");
    }
    fireEvent.submit(form);
    expect(calls.some((call) => call.path === "/api/schedules" && call.method === "POST")).toBe(
      false,
    );

    await user.click(screen.getByRole("combobox", { name: "Effort" }));
    await user.click(await screen.findByRole("option", { name: "deliberate" }));
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(
        calls.find((call) => call.path === "/api/schedules" && call.method === "POST")?.body,
      ).toMatchObject({
        model: "mimic/claude-haiku-5-5:deliberate",
        modelChoice: { model: "mimic/claude-haiku-5-5", thinking: "deliberate" },
      }),
    );
  });

  it("keeps a saved literal model distinct from the effort revealed when it disappears", async () => {
    const user = userEvent.setup();
    const client = new QueryClient();
    const literal = "mimic/claude-haiku-5-5:steady";
    const schedule = { ...DIGEST, model: literal, modelChoice: { model: literal, thinking: null } };
    let catalog = { ...MODELS, models: [...MODELS.models, literal] };
    const calls = renderSchedules(
      { schedules: [schedule], shown: "user:morning-digest" },
      {
        "GET /api/models": () => catalog,
        "PUT /api/schedules/:name": () => ({ ...schedule, title: `${DIGEST.title} revised` }),
      },
      client,
    );
    await user.click(screen.getByRole("button", { name: "Edit" }));
    await waitFor(() => expect(client.getQueryData(modelsQuery.queryKey)).toEqual(catalog));
    catalog = MODELS;
    await act(async () => {
      await client.invalidateQueries({ queryKey: modelsQuery.queryKey });
    });
    expect(
      await screen.findByText(
        `Saved model “${literal}” is no longer listed. Search to replace it.`,
      ),
    ).toBeTruthy();
    await user.type(screen.getByLabelText("Title"), " revised");
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    await user.click(save);
    await waitFor(() =>
      expect(calls.find((call) => call.method === "PUT")?.body).toMatchObject({
        model: literal,
        modelChoice: { model: literal, thinking: null },
        title: `${DIGEST.title} revised`,
      }),
    );
  });

  it("updates the newly created schedule instead of creating it again after more typing", async () => {
    const user = userEvent.setup();
    const { finish, pending } = holdResponse();
    const created = userSchedule({ name: "new-one", title: "Digest" });
    const calls = renderSchedules(
      { shown: "new" },
      {
        "POST /api/schedules": () => pending,
        "PUT /api/schedules/:name": () => ({ ...created, title: "Digest revised" }),
      },
    );
    await fill(user);
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save.hasAttribute("disabled")).toBe(false));
    await user.click(save);
    await waitFor(() => expect(calls.some((call) => call.path === "/api/schedules")).toBe(true));

    await user.type(screen.getByLabelText("Title"), " revised");
    finish(created);
    await user.click(await screen.findByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(calls.find((call) => call.method === "PUT")).toMatchObject({
        body: { title: "Digest revised" },
        path: "/api/schedules/new-one",
      }),
    );
  });

  it.each(["active", "background", "folded"])(
    "adopts a created schedule without losing its newer draft (%s dock tab)",
    async (place) => {
      const user = userEvent.setup();
      const { finish, pending } = holdResponse();
      const created = userSchedule({ name: "new-one", title: "Digest" });
      const refresh = holdResponse<SchedulesList>();
      let saved = false;
      const { calls, router } = await renderDockedSchedules(
        { live: true, shown: "new" },
        {
          "GET /api/schedules": () => (saved ? refresh.pending : schedulesList([PAUSED])),
          "POST /api/schedules": () => pending,
          "PUT /api/schedules/:name": () => ({ ...created, title: "Digest revised" }),
        },
      );
      await screen.findByRole("tabpanel", { name: "New schedule" });
      await fill(user);
      await user.click(screen.getByRole("button", { name: "Explain" }));
      const save = screen.getByRole("button", { name: "Save" });
      await waitFor(() => expect(save.hasAttribute("disabled")).toBe(false));
      await user.click(save);
      await waitFor(() =>
        expect(calls.some((call) => call.method === "POST" && call.path === "/api/schedules")).toBe(
          true,
        ),
      );
      await user.type(screen.getByLabelText("Title"), " revised");
      if (place === "folded") {
        await user.click(screen.getByRole("button", { name: "Hide panel" }));
      }
      if (place === "background") {
        await user.click(within(row(PAUSED.title)).getByRole("link", { name: PAUSED.title }));
        await screen.findByRole("tabpanel", { name: PAUSED.title });
      }

      saved = true;
      finish(created);
      if (place === "background") {
        await screen.findByRole("tab", { name: created.title });
        expect(screen.getByRole("tab", { name: PAUSED.title }).getAttribute("aria-selected")).toBe(
          "true",
        );
        expect(router.state.location.search).toMatchObject({ schedule: "user:weekly" });
      } else {
        await waitFor(() =>
          expect(router.state.location.search).toMatchObject({ schedule: "user:new-one" }),
        );
        if (place === "active") {
          expect(await screen.findByRole("tabpanel", { name: created.title })).toBeTruthy();
        } else {
          expect(screen.queryByRole("complementary", { name: "Side panel" })).toBeNull();
        }
      }
      refresh.finish(schedulesList([PAUSED, created]));
      await waitFor(() => expect(row(created.title)).toBeTruthy());

      await user.click(
        within(row(created.title)).getByRole("button", { name: `Actions for ${created.title}` }),
      );
      await user.click(await screen.findByRole("menuitem", { name: "Edit…" }));
      const panel = await screen.findByRole("tabpanel", { name: created.title });
      expect(within(panel).getByLabelText("Title")).toHaveProperty("value", "Digest revised");
      expect(screen.queryByRole("tab", { name: "New schedule" })).toBeNull();

      await user.click(within(panel).getByRole("button", { name: "Save" }));
      await waitFor(() =>
        expect(calls.find((call) => call.method === "PUT")).toMatchObject({
          body: { title: "Digest revised" },
          path: "/api/schedules/new-one",
        }),
      );
    },
  );

  it("keeps the confirmed schedule open when leaving and reopening Edit before the list sees it", async () => {
    const user = userEvent.setup();
    const refresh = holdResponse<SchedulesList>();
    const created = userSchedule({ name: "new-one", title: "Digest" });
    const updated = { ...created, title: "Digest updated" };
    let accepted = false;
    const { calls, router } = await renderDockedSchedules(
      { live: true, shown: "new" },
      {
        "GET /api/schedules": () => (accepted ? refresh.pending : schedulesList([PAUSED])),
        "POST /api/schedules": () => {
          accepted = true;
          return created;
        },
        "PUT /api/schedules/:name": () => updated,
      },
    );
    await screen.findByRole("tabpanel", { name: "New schedule" });
    await fill(user);
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    await user.click(save);

    const editor = await screen.findByRole("tabpanel", { name: created.title });
    await user.type(within(editor).getByLabelText("Title"), " discarded");
    await user.click(within(editor).getByRole("button", { name: "Cancel" }));
    const view = await screen.findByRole("tabpanel", { name: created.title });
    expect(within(table()).queryByText(created.title)).toBeNull();
    expect(router.state.location.search).toMatchObject({ schedule: "user:new-one" });

    await user.click(within(view).getByRole("button", { name: "Edit" }));
    const title = within(view).getByLabelText("Title");
    expect(title).toHaveProperty("value", created.title);
    refresh.finish(schedulesList([PAUSED]));
    await user.type(title, " updated");
    await user.click(within(view).getByRole("button", { name: "Explain" }));
    const update = within(view).getByRole("button", { name: "Save" });
    await waitFor(() => expect(update).toHaveProperty("disabled", false));
    await user.click(update);

    const settled = await screen.findByRole("tabpanel", { name: updated.title });
    expect(await within(settled).findByRole("button", { name: "Edit" })).toBeTruthy();
    expect(within(table()).queryByText(updated.title)).toBeNull();
    expect(calls.find((call) => call.method === "PUT")).toMatchObject({
      body: { title: updated.title },
      path: "/api/schedules/new-one",
    });
  });

  it("closes a newly created schedule on confirmed deletion even before the list sees it", async () => {
    const user = userEvent.setup();
    const createRefresh = holdResponse<SchedulesList>();
    const deletion = holdResponse<{ readonly removed: string }>();
    const deleteRefresh = holdResponse<SchedulesList>();
    const created = userSchedule({ name: "new-one", title: "Digest" });
    let listed: SchedulesList | Promise<SchedulesList> = schedulesList([PAUSED]);
    const { calls, router } = await renderDockedSchedules(
      { live: true, shown: "new" },
      {
        "DELETE /api/schedules/:name": () => deletion.pending,
        "GET /api/schedules": () => listed,
        "POST /api/schedules": () => {
          listed = createRefresh.pending;
          return created;
        },
      },
    );
    await screen.findByRole("link", { name: PAUSED.title });
    await fill(user);
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    await user.click(save);

    const panel = await screen.findByRole("tabpanel", { name: created.title });
    createRefresh.finish(schedulesList([PAUSED]));
    await user.click(await within(panel).findByRole("button", { name: "Delete" }));
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    await waitFor(() =>
      expect(
        calls.some(({ method, path }) => method === "DELETE" && path === "/api/schedules/new-one"),
      ).toBe(true),
    );
    expect(screen.getByRole("tab", { name: created.title })).toBeTruthy();
    expect(within(table()).queryByText(created.title)).toBeNull();

    listed = deleteRefresh.pending;
    deletion.finish({ removed: created.name });
    await waitFor(() => {
      expect(screen.queryByRole("tab", { name: created.title })).toBeNull();
      expect(router.state.location.search).not.toHaveProperty("schedule");
    });
    deleteRefresh.finish(schedulesList([PAUSED]));
  });

  it.each([
    { action: "Pause", edit: "after acknowledgement" },
    { action: "Resume", edit: "after acknowledgement" },
    { action: "Pause", edit: "before acknowledgement" },
    { action: "Resume", edit: "before acknowledgement" },
  ] as const)(
    "preserves the acknowledged $action when editing $edit before the list sees the schedule",
    async ({ action, edit }) => {
      const user = userEvent.setup();
      const toggle = holdResponse();
      const refresh = holdResponse<SchedulesList>();
      const stale = schedulesList([PAUSED]);
      const enabled = action === "Resume";
      const created = userSchedule({ enabled: !enabled, name: "new-one", title: "Digest" });
      const toggled = { ...created, enabled };
      const title = "Digest updated";
      const togglePath = `/api/schedules/new-one/${action.toLowerCase()}`;
      let listed: SchedulesList | Promise<SchedulesList> = stale;
      const { calls, client } = await renderDockedSchedules(
        { live: true, shown: "new" },
        {
          "GET /api/schedules": () => listed,
          "POST /api/schedules": () => created,
          [`POST /api/schedules/:name/${action.toLowerCase()}`]: () => toggle.pending,
          "PUT /api/schedules/:name": () => ({ ...toggled, title }),
        },
      );
      await screen.findByRole("link", { name: PAUSED.title });
      await fill(user);
      const draft = screen.getByRole("tabpanel", { name: "New schedule" });
      if (enabled) {
        await user.click(within(draft).getByRole("switch", { name: "Start enabled" }));
      }
      await submit(user, draft);

      const panel = await screen.findByRole("tabpanel", { name: created.title });
      expect(
        calls.find(({ method, path }) => method === "POST" && path === "/api/schedules"),
      ).toMatchObject({ body: { enabled: !enabled } });
      await user.click(await within(panel).findByRole("button", { name: action }));
      await waitFor(() =>
        expect(calls.some(({ method, path }) => method === "POST" && path === togglePath)).toBe(
          true,
        ),
      );
      const openEdit = async () => {
        await user.click(within(panel).getByRole("button", { name: "Edit" }));
        await user.type(within(panel).getByLabelText("Title"), " updated");
      };
      if (edit === "before acknowledgement") {
        await openEdit();
        expect(within(panel).getByRole("switch", { name: "Start enabled" })).toHaveProperty(
          "ariaChecked",
          String(!enabled),
        );
      }

      const reads = () =>
        calls.filter(({ method, path }) => method === "GET" && path === "/api/schedules").length;
      const readsBeforeToggle = reads();
      listed = refresh.pending;
      toggle.finish(toggled);
      try {
        await waitFor(() => expect(reads()).toBeGreaterThan(readsBeforeToggle));
        expect(within(table()).queryByText(created.title)).toBeNull();

        if (edit === "after acknowledgement") {
          await openEdit();
        }
        expect(within(panel).getByRole("switch", { name: "Start enabled" })).toHaveProperty(
          "ariaChecked",
          String(enabled),
        );
        await submit(user, panel);
        const write = () =>
          calls.find(({ method, path }) => method === "PUT" && path === "/api/schedules/new-one");
        await waitFor(() => expect(write()).toBeDefined());
        expect(write()?.body).toMatchObject({ enabled, title });
      } finally {
        refresh.finish(stale);
        await waitFor(() => expect(client.isMutating()).toBe(0));
      }
    },
  );

  it("keeps an explicit switch choice when sequential acknowledgements match and then disagree", async () => {
    const user = userEvent.setup();
    const pause = holdResponse();
    const update = holdResponse();
    const pauseRefresh = holdResponse<void>();
    const stale = schedulesList([PAUSED]);
    const created = userSchedule({ name: "new-one", title: "Digest" });
    const updated = { ...created, title: "Stored digest" };
    let onRead: (() => void) | undefined;
    const { calls } = await renderDockedSchedules(
      { live: true, shown: "new" },
      {
        "GET /api/schedules": () => {
          onRead?.();
          return stale;
        },
        "POST /api/schedules": () => created,
        "POST /api/schedules/:name/pause": () => pause.pending,
        "PUT /api/schedules/:name": () => update.pending,
      },
    );
    await screen.findByRole("link", { name: PAUSED.title });
    await fill(user);
    await submit(user, screen.getByRole("tabpanel", { name: "New schedule" }));

    const panel = await screen.findByRole("tabpanel", { name: created.title });
    await user.click(await within(panel).findByRole("button", { name: "Pause" }));
    await user.click(within(panel).getByRole("button", { name: "Edit" }));
    const form = within(panel);
    const title = form.getByLabelText("Title");
    await user.click(form.getByRole("switch", { name: "Start enabled" }));
    await submit(user, panel);
    await waitFor(() =>
      expect(calls.find(({ method }) => method === "PUT")?.body).toMatchObject({ enabled: false }),
    );
    await user.type(title, " draft");

    await act(async () => {
      onRead = () => pauseRefresh.finish();
      pause.finish({ ...created, enabled: false });
      await pauseRefresh.pending;
    });
    expect(form.getByRole("switch", { name: "Start enabled" })).toHaveProperty(
      "ariaChecked",
      "false",
    );

    update.finish(updated);
    await form.findByRole("button", { name: "Save" });
    expect(form.getByRole("switch", { name: "Start enabled" })).toHaveProperty(
      "ariaChecked",
      "false",
    );
    expect(form.getByLabelText("Title")).toHaveProperty("value", "Digest draft");
    await user.click(form.getByRole("button", { name: "Cancel" }));

    const settled = await screen.findByRole("tabpanel", { name: updated.title });
    expect(within(settled).getByRole("button", { name: "Pause" })).toBeTruthy();
    expect(within(table()).queryByText(updated.title)).toBeNull();
  });

  it("uses the first listed row over a create fallback arriving in the same commit", async () => {
    const user = userEvent.setup();
    const client = new QueryClient();
    const creation = holdResponse();
    const created = userSchedule({ name: "new-one", title: "Digest" });
    const listed = { ...created, enabled: false };
    const calls = serveSchedules({ "POST /api/schedules": () => creation.pending });
    const { rerender } = render(<Harness shown="new" />, {
      wrapper: ({ children }) => (
        <QueryClientProvider client={client}>
          <SidebarProvider>{children}</SidebarProvider>
        </QueryClientProvider>
      ),
    });
    await fill(user);
    await submit(user, document.body);
    await waitFor(() =>
      expect(calls.some(({ method, path }) => method === "POST" && path === "/api/schedules")).toBe(
        true,
      ),
    );
    await user.type(screen.getByLabelText("Title"), " draft");

    await act(async () => {
      creation.finish(created);
      await waitFor(() => expect(client.isMutating()).toBe(0));
      rerender(<Harness schedules={[listed]} shown="new" />);
    });
    expect(row(created.title).textContent).toContain("paused");
    expect(screen.getByRole("switch", { name: "Start enabled" })).toHaveProperty(
      "ariaChecked",
      "false",
    );
    expect(screen.getByLabelText("Title")).toHaveProperty("value", "Digest draft");

    rerender(<Harness schedules={[created]} shown="new" />);
    expect(screen.getByRole("switch", { name: "Start enabled" })).toHaveProperty(
      "ariaChecked",
      "false",
    );
  });

  it("closes a saved editor when only the server rebases its switch during refresh", async () => {
    const user = userEvent.setup();
    const client = new QueryClient();
    const refresh = holdResponse<typeof fixture>();
    const created = userSchedule({ name: "new-one", title: "Digest" });
    const listed = { ...created, enabled: false };
    let snapshotReads = 0;
    serveSchedules({
      "GET /api/snapshot": () => (++snapshotReads === 1 ? fixture : refresh.pending),
      "POST /api/schedules": () => created,
    });

    const { rerender } = render(<Harness shown="new" />, {
      wrapper: ({ children }) => (
        <QueryClientProvider client={client}>
          <SidebarProvider>
            <SnapshotReader />
            {children}
          </SidebarProvider>
        </QueryClientProvider>
      ),
    });
    await waitFor(() => expect(client.getQueryData(snapshotQuery(PROJECT).queryKey)).toBeDefined());
    await fill(user);
    await submit(user, document.body);
    await waitFor(() => expect(snapshotReads).toBe(2));

    rerender(<Harness schedules={[listed]} shown="new" />);
    expect(screen.getByRole("switch", { name: "Start enabled" })).toHaveProperty(
      "ariaChecked",
      "false",
    );
    refresh.finish(fixture);

    await screen.findByRole("button", { name: "Resume" });
    expect(screen.queryByLabelText("Title")).toBeNull();
  });

  it("returns to the latest acknowledged schedule when canceling a newer draft before list catch-up", async () => {
    const user = userEvent.setup();
    const update = holdResponse();
    const updateRefresh = holdResponse<SchedulesList>();
    const stale = schedulesList([PAUSED]);
    const created = userSchedule({ name: "new-one", title: "Digest" });
    const acknowledged = { ...created, title: "Stored digest", prompt: "Stored prompt." };
    let listed: SchedulesList | Promise<SchedulesList> = stale;
    const { calls, client } = await renderDockedSchedules(
      { live: true, shown: "new" },
      {
        "GET /api/schedules": () => listed,
        "POST /api/schedules": () => created,
        "PUT /api/schedules/:name": () => update.pending,
      },
    );
    await screen.findByRole("link", { name: PAUSED.title });
    await fill(user);
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    await user.click(save);

    const panel = await screen.findByRole("tabpanel", { name: created.title });
    await user.click(await within(panel).findByRole("button", { name: "Edit" }));
    const title = within(panel).getByLabelText("Title");
    await user.type(title, " changed");
    await user.click(within(panel).getByRole("button", { name: "Explain" }));
    const edit = within(panel).getByRole("button", { name: "Save" });
    await waitFor(() => expect(edit).toHaveProperty("disabled", false));
    await user.click(edit);
    await waitFor(() =>
      expect(calls.find(({ method }) => method === "PUT")?.body).toMatchObject({
        title: "Digest changed",
      }),
    );
    await user.type(title, " draft");

    const reads = () =>
      calls.filter(({ method, path }) => method === "GET" && path === "/api/schedules").length;
    const readsBeforeUpdate = reads();
    listed = updateRefresh.pending;
    update.finish(acknowledged);
    await waitFor(() => expect(reads()).toBeGreaterThan(readsBeforeUpdate));
    expect(within(panel).getByLabelText("Title")).toHaveProperty("value", "Digest changed draft");
    await user.click(within(panel).getByRole("button", { name: "Cancel" }));

    const settled = await screen.findByRole("tabpanel", { name: acknowledged.title });
    expect(within(settled).getByRole("heading", { name: acknowledged.title })).toBeTruthy();
    expect(within(settled).getByText(acknowledged.prompt)).toBeTruthy();
    updateRefresh.finish(stale);
    await waitFor(() => expect(client.isMutating()).toBe(0));
    expect(screen.getByRole("tabpanel", { name: acknowledged.title })).toBeTruthy();
    expect(within(table()).queryByText(acknowledged.title)).toBeNull();
  });

  it.each(["accepted", "refused", "not submitted"] as const)(
    "reconciles a dismissed edit's late acknowledgement when its replacement is %s",
    async (replacement) => {
      const user = userEvent.setup();
      const first = holdResponse();
      const second = holdResponse<UserSchedule | Response>();
      const created = userSchedule({ name: "new-one", title: "Digest" });
      const earlier = { ...created, title: "Earlier digest", prompt: "Earlier prompt." };
      const later = { ...created, title: "Later digest", prompt: "Later prompt." };
      const { calls, client } = await renderDockedSchedules(
        { live: true, shown: "new" },
        {
          "GET /api/schedules": () => schedulesList([PAUSED]),
          "POST /api/schedules": () => created,
          "PUT /api/schedules/:name": ({ body }) =>
            body !== null &&
            typeof body === "object" &&
            "title" in body &&
            body.title === earlier.title
              ? first.pending
              : second.pending,
        },
      );
      await screen.findByRole("link", { name: PAUSED.title });
      await fill(user);
      const submit = async (container: HTMLElement) => {
        await user.click(within(container).getByRole("button", { name: "Explain" }));
        const save = within(container).getByRole("button", { name: "Save" });
        await waitFor(() => expect(save).toHaveProperty("disabled", false));
        await user.click(save);
      };
      await submit(await screen.findByRole("tabpanel", { name: "New schedule" }));
      const panel = await screen.findByRole("tabpanel", { name: created.title });
      const cancel = () => user.click(within(panel).getByRole("button", { name: "Cancel" }));
      const edit = async (title: string) => {
        await user.click(await within(panel).findByRole("button", { name: "Edit" }));
        const input = within(panel).getByLabelText("Title");
        await user.clear(input);
        await user.type(input, title);
      };
      const writes = () =>
        calls.filter(({ method, path }) => method === "PUT" && path === "/api/schedules/new-one");

      await edit(earlier.title);
      await submit(panel);
      await waitFor(() => expect(writes()[0]?.body).toMatchObject({ title: earlier.title }));
      await cancel();

      if (replacement !== "not submitted") {
        await edit(later.title);
        await submit(panel);
        await waitFor(() => expect(writes()[1]?.body).toMatchObject({ title: later.title }));
        if (replacement === "accepted") {
          second.finish(later);
          const confirmed = await screen.findByRole("tabpanel", { name: later.title });
          expect(await within(confirmed).findByRole("button", { name: "Edit" })).toBeTruthy();
        } else {
          second.finish(Response.json({ error: "Edit refused" }, { status: 422 }));
          expect(await within(panel).findByText("Edit refused")).toBeTruthy();
          await cancel();
        }
      }

      first.finish(earlier);
      await waitFor(() => expect(client.isMutating()).toBe(0));
      const expected = replacement === "accepted" ? later : earlier;
      const settled = await screen.findByRole("tabpanel", { name: expected.title });
      expect(within(settled).getByRole("heading", { name: expected.title })).toBeTruthy();
      expect(within(settled).getByText(expected.prompt)).toBeTruthy();
      expect(within(table()).queryByText(expected.title)).toBeNull();
    },
  );

  it("stops using the create response after the live list has shown the schedule", async () => {
    const user = userEvent.setup();
    const creation = holdResponse();
    const refresh = holdResponse<SchedulesList>();
    const created = userSchedule({ name: "new-one", title: "Digest" });
    let accepted = false;
    let deleted = false;
    const { calls } = await renderDockedSchedules(
      { live: true, shown: "new" },
      {
        "DELETE /api/schedules/:name": ({ params }) => {
          deleted = true;
          return { removed: params.name };
        },
        "GET /api/schedules": () =>
          deleted ? schedulesList([PAUSED]) : accepted ? refresh.pending : schedulesList([PAUSED]),
        "POST /api/schedules": () => creation.pending,
      },
    );
    await screen.findByRole("tabpanel", { name: "New schedule" });
    await fill(user);
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toHaveProperty("disabled", false));
    await user.click(save);
    await waitFor(() =>
      expect(calls.some((call) => call.path === "/api/schedules" && call.method === "POST")).toBe(
        true,
      ),
    );
    await user.type(screen.getByLabelText("Title"), " revised");

    accepted = true;
    creation.finish(created);
    const panel = await screen.findByRole("tabpanel", { name: created.title });
    expect(within(panel).getByLabelText("Title")).toHaveProperty("value", "Digest revised");
    expect(within(table()).queryByText(created.title)).toBeNull();

    refresh.finish(schedulesList([PAUSED, created]));
    await waitFor(() => expect(row(created.title)).toBeTruthy());
    await user.click(
      within(row(created.title)).getByRole("button", { name: `Actions for ${created.title}` }),
    );
    await user.click(await screen.findByRole("menuitem", { name: "Delete…" }));
    await user.click(await screen.findByRole("button", { name: "Delete" }));

    await waitFor(() => expect(within(table()).queryByText(created.title)).toBeNull());
    await waitFor(() => expect(screen.queryByRole("tab", { name: created.title })).toBeNull());
    expect(screen.queryByLabelText("Title")).toBeNull();
  });

  it("does not replace a fresh new editor when a discarded one's creation succeeds", async () => {
    const user = userEvent.setup();
    const { finish, pending } = holdResponse();
    const created = userSchedule({ name: "new-one", title: "Digest" });
    let listed = [PAUSED];
    const { calls } = await renderDockedSchedules(
      { live: true, shown: "new" },
      {
        "GET /api/schedules": () => schedulesList(listed),
        "POST /api/schedules": () => pending,
      },
    );
    await screen.findByRole("tabpanel", { name: "New schedule" });
    await fill(user);
    await user.click(screen.getByRole("button", { name: "Explain" }));
    const save = screen.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save.hasAttribute("disabled")).toBe(false));
    await user.click(save);
    await waitFor(() =>
      expect(calls.some((call) => call.method === "POST" && call.path === "/api/schedules")).toBe(
        true,
      ),
    );
    await waitFor(() => expect(row(PAUSED.title)).toBeTruthy());
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    await user.click(screen.getByRole("button", { name: "Add schedule" }));
    await user.type(await screen.findByLabelText("Title"), "Unrelated new schedule");

    listed = [PAUSED, created];
    finish(created);
    await waitFor(() => expect(row(created.title)).toBeTruthy());
    expect(screen.getByLabelText("Title")).toHaveProperty("value", "Unrelated new schedule");
    expect(screen.queryByRole("tab", { name: created.title })).toBeNull();
  });

  it("reads a crontab expression on its own once typing rests, without Explain", async () => {
    const user = userEvent.setup();
    const calls = renderSchedules({ shown: "new" });
    await user.type(screen.getByLabelText("When"), "0 9 * * 1-5");
    await waitFor(() => expect(calls.some((c) => c.path === "/api/schedules/explain")).toBe(true));
  });
});
