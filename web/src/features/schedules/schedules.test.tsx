import type { Snapshot } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { View } from "@overlord/core/table/view";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/ui/sidebar";
import { SCHEDULES_VIEW, SchedulesPage } from "./SchedulesPage";

const PROJECT = "/test/workspace";
/** The clock the route hands the page: 2027-01-15T08:00:30Z, the age step it reads at. */
const NOW = 1_800_000_030_000;
const SNAPSHOT: Snapshot = snapshotOf(fixture);

/** The page with its view held in state, as the route holds it in the URL. */
function Harness({ snapshot, initial }: { readonly snapshot: Snapshot; readonly initial: View }) {
  const [view, setView] = useState(initial);
  return (
    <SchedulesPage
      hrefOf={() => "#"}
      now={NOW}
      onView={setView}
      open={vi.fn()}
      project={PROJECT}
      snapshot={snapshot}
      view={view}
    />
  );
}

function renderSchedules(snapshot: Snapshot = SNAPSHOT, initial: View = SCHEDULES_VIEW) {
  window.localStorage.clear();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SidebarProvider>
        <Harness initial={initial} snapshot={snapshot} />
      </SidebarProvider>
    </QueryClientProvider>,
  );
}

/** The fixture with its cron rows replaced. */
function withCrons(crons: readonly object[] | null): Snapshot {
  return snapshotOf({ ...fixture, crons });
}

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

const SCHEDULES = [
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
  it("lists each schedule in words, whether it is on, when it runs next and how it last ended", () => {
    // Ungrouped, so the state is not said by a group row instead.
    renderSchedules(withCrons(SCHEDULES), { ...SCHEDULES_VIEW, group: null });
    const slack = row("scout-scan:slack");
    expect(slack.textContent).toContain("Every hour");
    expect(slack.textContent).toContain("on");
    expect(slack.textContent).toContain("in 1h");
    expect(slack.textContent).toContain("ok 1h ago");
    // Off: no next firing, only how its last run ended, in error's colour.
    const digest = row("digest");
    expect(digest.textContent).toContain("Every weekday at 09:30");
    expect(digest.textContent).toContain("off");
    expect(digest.textContent).toContain("error 30m ago");
    expect(within(digest).getByText("error 30m ago").className).toContain("text-destructive");
    expect(within(slack).getByText("ok 1h ago").className).not.toContain("text-destructive");
    // A shape it has no words for is shown as written.
    expect(within(row("boot")).getByText("@reboot").tagName).toBe("CODE");
  });

  it("groups the rows by state, each group folding on its header", async () => {
    renderSchedules(withCrons(SCHEDULES));
    const rows = within(table());
    expect(rows.getByRole("button", { name: /^On\s*2$/u })).toBeTruthy();
    expect(rows.getByRole("button", { name: /^Off\s*1$/u })).toBeTruthy();
    await userEvent.click(rows.getByRole("button", { name: /^Off\s*1$/u }));
    expect(rows.queryByText("digest")).toBeNull();
  });

  it("on a phone, says what each value on a row's second line is", () => {
    vi.stubGlobal("innerWidth", 390);
    renderSchedules(withCrons(SCHEDULES));
    const slack = row("scout-scan:slack");
    expect(slack.textContent).toContain("next in 1h");
    expect(slack.textContent).toContain("last run ok 1h ago");
    // Grouped by state, the group row says "On": the row does not repeat it.
    expect(within(slack).queryByText("on")).toBeNull();
  });

  it("says so when nothing is scheduled", () => {
    renderSchedules(withCrons(null));
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.getByText("No schedules")).toBeTruthy();
  });
});
