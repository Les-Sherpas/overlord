import type { Snapshot, UserSchedule } from "@overlord/api/client/types.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import {
  explained,
  scheduleRun,
  schedulesList,
  userSchedule,
} from "@overlord/api/testing/schedules";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { View } from "@overlord/core/table/view";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { SCHEDULES_VIEW, SchedulesPage } from "./SchedulesPage";

afterEach(cleanup);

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
  readonly error?: string | null;
  readonly shown?: string | null;
  readonly crons?: readonly object[] | null;
  readonly initial?: View;
};

/** The page with its view and its open row held in state, as the route holds them in the URL. */
function Harness({ crons, schedules, error, shown: open, initial }: Setup) {
  const [view, setView] = useState(initial ?? SCHEDULES_VIEW);
  const [shown, show] = useState<string | null>(open ?? null);
  return (
    <SchedulesPage
      hrefOf={() => "#"}
      mine={{
        error: error ?? null,
        retry: vi.fn(),
        roles: schedulesList([]).roles,
        schedules: schedules ?? [],
      }}
      now={NOW}
      onView={setView}
      open={vi.fn()}
      panel={{ hrefOf: (id) => `/schedules?schedule=${id}`, show, shown }}
      project={PROJECT}
      snapshot={snapshotWith(crons === undefined ? SYSTEM : crons)}
      view={view}
    />
  );
}

function renderSchedules(setup: Setup = {}): Call[] {
  window.localStorage.clear();
  const calls = serve({
    "GET /api/models": () => ({ models: ["mimic/claude-haiku-5-5"], no_tool_choice: [] }),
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
  });
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SidebarProvider>
        <Harness {...setup} />
      </SidebarProvider>
    </QueryClientProvider>,
  );
  return calls;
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

  it("reads a crontab expression on its own once typing rests, without Explain", async () => {
    const user = userEvent.setup();
    const calls = renderSchedules({ shown: "new" });
    await user.type(screen.getByLabelText("When"), "0 9 * * 1-5");
    await waitFor(() => expect(calls.some((c) => c.path === "/api/schedules/explain")).toBe(true));
  });
});
