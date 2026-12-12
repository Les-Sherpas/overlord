import type {
  ModelOverrideView,
  ProcessEntry,
  ProcessesView,
} from "@overlord/api/client/types.gen";
import type { View } from "@overlord/core/table/view";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/ui/sidebar";
import { stubMatchMedia } from "@/test/matchMedia";
import { PROCESSES_VIEW, ProcessesPage } from "./ProcessesPage";

const PROJECT = "/test/workspace";
const NOW = 1_800_000_000_000;

function entry(over: Partial<ProcessEntry> & Pick<ProcessEntry, "id">): ProcessEntry {
  return {
    session: "Ann",
    command: "bun test ./test",
    cwd: "/repo",
    footprint: { error: "", status: "ready" },
    load: "heavy",
    loadBy: null,
    position: 0,
    running: true,
    service: false,
    since: NOW - 60_000,
    ticket: { id: "BF", title: "Port the queue" },
    untrackedBy: null,
    workspace: PROJECT,
    ...over,
  };
}

const axis = {
  sessions: 2250,
  builds: 4000,
  left: 2200,
  measured: 7800,
  other: 1750,
  reserve: 1800,
  total: 12000,
};
const BUSY: ProcessesView = {
  sessions: 9,
  cpu: axis,
  enabled: true,
  entries: [
    entry({ session: "Cleo", command: "cargo nextest run", id: "cleo", ticket: null }),
    entry({ command: "biome check", id: "b", load: "light", position: 2, running: false }),
    entry({ session: "Bob", id: "a", position: 1, running: false }),
  ],
  ram: {
    sessions: 6912,
    builds: 8192,
    left: 10036,
    measured: 18432,
    other: 4352,
    reserve: 7372,
    total: 36864,
  },
  source: "measured",
};

function Harness({
  data,
  cancel,
  fallbacks,
  force,
  initial,
  untrack,
}: {
  readonly data: ProcessesView;
  readonly cancel: (e: ProcessEntry) => void;
  readonly fallbacks: ReadonlyMap<string, ModelOverrideView>;
  readonly force: (e: ProcessEntry) => void;
  readonly initial: View;
  readonly untrack: (e: ProcessEntry) => void;
}) {
  const [view, setView] = useState(initial);
  return (
    <ProcessesPage
      cancel={cancel}
      data={data}
      fallbacks={fallbacks}
      force={force}
      hrefOf={(link) => `${link.to}?${new URLSearchParams(link.search).toString()}`}
      now={NOW}
      onView={setView}
      open={() => undefined}
      project={PROJECT}
      untrack={untrack}
      view={view}
    />
  );
}

function renderPage(
  data: ProcessesView = BUSY,
  {
    fallbacks = new Map(),
    view = PROCESSES_VIEW,
  }: { readonly fallbacks?: ReadonlyMap<string, ModelOverrideView>; readonly view?: View } = {},
) {
  window.localStorage.clear();
  const cancel = vi.fn();
  const force = vi.fn();
  const untrack = vi.fn();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SidebarProvider>
        <Harness
          cancel={cancel}
          data={data}
          fallbacks={fallbacks}
          force={force}
          initial={view}
          untrack={untrack}
        />
      </SidebarProvider>
    </QueryClientProvider>,
  );
  return { cancel, force, untrack };
}

describe("the Processes page", () => {
  it("lists what runs, then the queue in admission order", () => {
    renderPage();
    const rows = within(screen.getByRole("table", { name: "Processes" })).getAllByRole("row");
    const text = rows.map((r) => r.textContent ?? "");
    const at = (needle: string) => text.findIndex((t) => t.includes(needle));
    expect(at("Running")).toBeLessThan(at("#1"));
    expect(at("#1")).toBeLessThan(at("#2"));
    expect(text[at("#1")]).toContain("Bob");
    const pool = screen.getByRole("region", { name: "Processing pool" });
    expect(within(pool).getByText("1 running · 2 queued")).toBeTruthy();
    expect(within(pool).getByText("9 sessions working")).toBeTruthy();
  });

  it("kills a process only once confirmed, from its named actions menu", async () => {
    const { cancel } = renderPage();
    expect(screen.queryByRole("button", { name: /^Kill / })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Actions for biome check" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Kill process" }));
    expect(screen.getByText("Kill the process?")).toBeTruthy();
    expect(cancel).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Keep it" }));
    expect(cancel).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Actions for biome check" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Kill process" }));
    await userEvent.click(screen.getByRole("button", { name: "Kill process" }));
    expect(cancel).toHaveBeenCalledWith(expect.objectContaining({ id: "b" }));
  });

  it("gives a phone the same named menu, with Force run in it", async () => {
    stubMatchMedia(true);
    const { cancel } = renderPage();
    await userEvent.click(screen.getByRole("button", { name: "Actions for biome check" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Kill process" }));
    expect(screen.getByText("Kill the process?")).toBeTruthy();
    expect(cancel).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Kill process" }));
    expect(cancel).toHaveBeenCalledWith(expect.objectContaining({ id: "b" }));
  });

  it("forces a queued process once confirmed; a running one offers no force", async () => {
    const { force } = renderPage();
    expect(screen.getAllByRole("button", { name: /^Force run / })).toHaveLength(2);
    await userEvent.click(screen.getByRole("button", { name: "Force run biome check" }));
    expect(screen.getByText(/Runs now, over the CPU\/memory budget/u)).toBeTruthy();
    expect(force).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Force run" }));
    expect(force).toHaveBeenCalledWith(expect.objectContaining({ id: "b" }));
  });

  it("shows what the Mac holds against what it has beside macOS, and the room left for builds", async () => {
    renderPage();
    expect(screen.getByRole("meter", { name: "CPU: 8 of 10.2 cores in use" })).toBeTruthy();
    expect(screen.getByRole("meter", { name: "Memory: 19 of 28.8 GiB in use" })).toBeTruthy();
    // On a phone "for builds" is said to a screen reader only, so the words span two elements.
    const whole = (text: string) => (_: string, el: Element | null) => el?.textContent === text;
    expect(screen.getByText(whole("2.2 cores left for builds"))).toBeTruthy();
    expect(screen.getByText(whole("9.8 GiB left for builds"))).toBeTruthy();
    expect(screen.getByText("Measured on this Mac")).toBeTruthy();
    // The breakdown opens from the meter's heading, on a tap as on a hover.
    await userEvent.click(screen.getByRole("button", { name: /^CPU/u }));
    expect(
      await screen.findByText(
        "12 cores on this Mac · 7.8 measured in use (builds just started count in full) · 1.8 kept for macOS · 1.8 the rest of the Mac: macOS, apps, work outside the queue · 2.3 held by working agents · 4 the queue's builds · 2.2 left for builds",
      ),
    ).toBeTruthy();
  });

  it("says when the Mac's load is unread and the pool counts declared loads only", async () => {
    const declared = { ...BUSY.cpu, left: 3950, measured: null, other: 0 };
    renderPage({ ...BUSY, cpu: declared, source: "unsampled" });
    expect(screen.getByText("Mac's load unread: declared loads only")).toBeTruthy();
    expect(screen.getByRole("meter", { name: "CPU: 6.3 of 10.2 cores in use" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: /^CPU/u }));
    expect(
      await screen.findByText(
        "12 cores on this Mac · 1.8 kept for macOS · 0 the rest of the Mac: macOS, apps, work outside the queue · 2.3 held by working agents · 4 the queue's builds · 4 left for builds",
      ),
    ).toBeTruthy();
  });

  it("groups services and untracked rows, and stops tracking without killing", async () => {
    const { untrack } = renderPage({
      ...BUSY,
      entries: [
        entry({ command: "bun run dev", id: "srv", load: "none", running: false, service: true }),
        entry({ command: "vite", id: "u", running: true, untrackedBy: "user" }),
        entry({ command: "cargo build", id: "r", running: true }),
      ],
    });
    expect(screen.getByText("1 running · 0 queued · 2 long-running")).toBeTruthy();
    // A service's stop is the kill; it offers no "stop tracking" (it holds no slot).
    await userEvent.click(screen.getByRole("button", { name: "Actions for bun run dev" }));
    expect(await screen.findByRole("menuitem", { name: "Stop service" })).toBeTruthy();
    expect(screen.queryByRole("menuitem", { name: /^Stop tracking/u })).toBeNull();
    await userEvent.keyboard("{Escape}");
    // A running build offers "stop tracking".
    await userEvent.click(screen.getByRole("button", { name: "Actions for cargo build" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: /^Stop tracking/u }));
    expect(untrack).toHaveBeenCalledWith(expect.objectContaining({ id: "r" }));
  });

  it("says when nothing runs", () => {
    renderPage({ ...BUSY, entries: [] });
    expect(screen.getByText("Nothing running")).toBeTruthy();
    expect(screen.queryByRole("table")).toBeNull();
  });

  it("with the queue off, shows a centered card linking its switch, and lists services below", () => {
    renderPage({
      ...BUSY,
      enabled: false,
      entries: [
        entry({ command: "bun run dev", id: "srv", load: "none", running: false, service: true }),
      ],
    });
    expect(screen.getByText("The processing queue is off")).toBeTruthy();
    expect(screen.getByRole("link", { name: "Turn on in Settings" }).getAttribute("href")).toBe(
      "/settings?project=%2Ftest%2Fworkspace&section=capacity",
    );
    // The queue is off but the service still runs: it is listed and stoppable.
    expect(screen.getByRole("table")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Actions for bun run dev" })).toBeTruthy();
  });

  it("says on the load why it is what it is: the rank, or the launcher and the ranking's state", () => {
    renderPage({
      ...BUSY,
      entries: [
        entry({
          id: "ranked",
          loadBy: { file: "package.json", name: "test", why: "the whole suite" },
        }),
        entry({
          command: "bun run e2e",
          footprint: { error: "", status: "pending" },
          id: "pending",
          position: 1,
          running: false,
        }),
        entry({
          command: "cargo build",
          footprint: { error: "402 Payment Required", status: "failed" },
          id: "failed",
          position: 2,
          running: false,
        }),
      ],
    });
    const titles = screen.getAllByTitle(/./u).map((e) => e.getAttribute("title"));
    expect(titles).toContain("test (package.json): the whole suite");
    expect(titles).toContain(
      "From the command's launcher; this repository's commands are being ranked",
    );
    expect(titles).toContain(
      "From the command's launcher; ranking this repository's commands failed: 402 Payment Required",
    );
  });

  it("says in a row's menu what the table says on hover or at a desk only: the full command, where it runs, its ticket and why its load", async () => {
    renderPage({
      ...BUSY,
      entries: [
        entry({
          command: "bun test ./test --coverage",
          cwd: "/repo/web",
          id: "ranked",
          loadBy: { file: "package.json", name: "test", why: "the whole suite" },
        }),
      ],
    });
    await userEvent.click(
      screen.getByRole("button", { name: "Actions for bun test ./test --coverage" }),
    );
    const menu = await screen.findByRole("menu");
    expect(within(menu).getByText("bun test ./test --coverage")).toBeTruthy();
    expect(within(menu).getByText("in /repo/web")).toBeTruthy();
    expect(within(menu).getByText("Ticket BF: Port the queue")).toBeTruthy();
    expect(within(menu).getByText("Heavy load: test (package.json): the whole suite")).toBeTruthy();
  });

  it("on a phone, folds the place and how long under who asked, each with its word, and leaves Running to its group", () => {
    vi.stubGlobal("innerWidth", 390);
    renderPage();
    const rows = within(screen.getByRole("table", { name: "Processes" })).getAllByRole("row");
    const text = (needle: string) => rows.find((r) => r.textContent?.includes(needle))?.textContent;
    expect(text("Bob")).toContain("queue #1");
    expect(text("Bob")).toContain("waiting 1m");
    expect(text("Cleo")).toContain("up 1m");
    expect(text("Cleo")).not.toContain("Running");
  });

  it("sorted by state, puts what runs first, then the queue, then services, then untracked rows", () => {
    renderPage(
      {
        ...BUSY,
        entries: [
          entry({ command: "vite", id: "u", untrackedBy: "user" }),
          entry({ command: "bun run dev", id: "srv", running: false, service: true }),
          entry({ command: "biome check", id: "q", position: 1, running: false }),
          entry({ command: "cargo build", id: "r" }),
        ],
      },
      { view: { ...PROCESSES_VIEW, group: null, sort: [{ desc: false, id: "state" }] } },
    );
    const rows = within(screen.getByRole("table", { name: "Processes" })).getAllByRole("row");
    const at = (needle: string) => rows.findIndex((r) => (r.textContent ?? "").includes(needle));
    expect(at("cargo build")).toBeLessThan(at("biome check"));
    expect(at("biome check")).toBeLessThan(at("bun run dev"));
    expect(at("bun run dev")).toBeLessThan(at("vite"));
  });

  it("opens the chat of a session of this workspace from its row, and only names one of another with its workspace", () => {
    renderPage({
      ...BUSY,
      entries: [
        entry({ id: "here", session: "Ann" }),
        entry({ id: "there", position: 1, running: false, session: "Zed", workspace: "/other/ws" }),
      ],
    });
    expect(screen.getByRole("link", { name: /^Ann/u }).getAttribute("href")).toContain(
      "/sessions/",
    );
    expect(screen.queryByRole("link", { name: /Zed/u })).toBeNull();
    expect(screen.getByText("Zed")).toBeTruthy();
    expect(screen.getByText("/other/ws")).toBeTruthy();
  });

  it("says under the session that asked when it is on the provider fallback, and for what", () => {
    const fallback = {
      back: "claude-opus",
      configured: "claude-opus",
      model: "gpt-5",
      reason: "Anthropic answered 529",
      since: "2027-01-15T08:00:00Z",
    };
    renderPage(
      {
        ...BUSY,
        entries: [
          entry({ id: "a", session: "Ann" }),
          entry({ id: "b", position: 1, running: false, session: "Bob" }),
        ],
      },
      {
        fallbacks: new Map([
          ["Ann", { ...fallback, session: "Ann", slug: "BF" }],
          ["Bob", { ...fallback, session: "Bob", slug: null }],
        ]),
      },
    );
    const marks = screen.getAllByText(/^on fallback/u).map((e) => e.textContent);
    expect(marks).toEqual(["on fallback gpt-5 for BF", "on fallback gpt-5 for its turn"]);
  });
});
