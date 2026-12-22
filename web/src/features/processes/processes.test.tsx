import type {
  ModelOverrideView,
  ProcessEntry,
  ProcessesView,
} from "@overlord/api/client/types.gen";
import { LOAD_WORD } from "@overlord/core/processes/rows";
import type { View } from "@overlord/core/table/view";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { SidebarProvider } from "@/components/organisms/Sidebar";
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
    ticket: { id: "BF", slug: "port-the-queue", title: "Port the queue" },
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
  held: null,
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
  removeQueued,
  untrack,
}: {
  readonly data: ProcessesView;
  readonly cancel: (e: ProcessEntry) => void;
  readonly fallbacks: ReadonlyMap<string, ModelOverrideView>;
  readonly force: (e: ProcessEntry) => void;
  readonly initial: View;
  readonly removeQueued: (e: ProcessEntry) => void;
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
      removeQueued={removeQueued}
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
  const removeQueued = vi.fn();
  const untrack = vi.fn();
  const client = new QueryClient();
  const page = (current: ProcessesView) => (
    <QueryClientProvider client={client}>
      <TooltipProvider delay={0}>
        <SidebarProvider>
          <Harness
            cancel={cancel}
            data={current}
            fallbacks={fallbacks}
            force={force}
            initial={view}
            removeQueued={removeQueued}
            untrack={untrack}
          />
        </SidebarProvider>
      </TooltipProvider>
    </QueryClientProvider>
  );
  const { rerender } = render(page(data));
  return {
    cancel,
    force,
    removeQueued,
    untrack,
    update: (next: ProcessesView) => rerender(page(next)),
  };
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
    await userEvent.click(screen.getByRole("button", { name: "Actions for cargo nextest run" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Kill process" }));
    expect(screen.getByText("Kill the process?")).toBeTruthy();
    expect(cancel).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Keep it" }));
    expect(cancel).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Actions for cargo nextest run" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Kill process" }));
    await userEvent.click(screen.getByRole("button", { name: "Kill process" }));
    expect(cancel).toHaveBeenCalledWith(expect.objectContaining({ id: "cleo" }));
  });

  it("gives a phone the same named menu, with Force run in it", async () => {
    stubMatchMedia(true);
    const { cancel } = renderPage();
    await userEvent.click(screen.getByRole("button", { name: "Actions for cargo nextest run" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Kill process" }));
    expect(screen.getByText("Kill the process?")).toBeTruthy();
    expect(cancel).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Kill process" }));
    expect(cancel).toHaveBeenCalledWith(expect.objectContaining({ id: "cleo" }));
  });

  it("forces a queued process once confirmed; a running one offers no force", async () => {
    const { force } = renderPage();
    expect(screen.getAllByRole("button", { name: /^Force run / })).toHaveLength(2);
    await userEvent.click(screen.getByRole("button", { name: "Force run biome check" }));
    expect(within(screen.getByRole("alertdialog")).getByText("biome check")).toBeTruthy();
    expect(screen.getByText(/runs now, over the CPU\/memory budget/u)).toBeTruthy();
    expect(force).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Force run" }));
    expect(force).toHaveBeenCalledWith(expect.objectContaining({ id: "b" }));
  });

  it("shows what the Mac holds against what it has beside macOS, and the room left for builds", async () => {
    renderPage();
    const cpu = screen.getByRole("meter", { name: "CPU" });
    expect(cpu.getAttribute("aria-valuetext")).toBe("8 of 10.2 cores in use");
    expect(screen.getByRole("meter", { name: "Memory" }).getAttribute("aria-valuetext")).toBe(
      "19 of 28.8 GiB in use",
    );
    const whole = (text: string) => (_: string, el: Element | null) => el?.textContent === text;
    expect(screen.getByText(whole("2.2 cores left for builds"))).toBeTruthy();
    expect(screen.getByText(whole("9.8 GiB left for builds"))).toBeTruthy();
    expect(screen.getByText("Measured on this Mac")).toBeTruthy();
    // The breakdown opens from the meter's heading, on a tap as on a hover: its parts add up to the in-use figure.
    await userEvent.click(screen.getByRole("button", { name: /^CPU/u }));
    const rows = within((await screen.findByText("Agents working")).closest("dl") as HTMLElement);
    const term = (label: string) => rows.getByText(label).nextElementSibling?.textContent;
    expect(term("Agents working")).toBe("2.3");
    expect(term("Builds from the queue")).toBe("4");
    expect(term("Other apps and the system")).toBe("1.7");
    expect(term("In use")).toBe("8");
    expect(term("On this Mac")).toBe("12");
    expect(term("Kept free for macOS")).toBe("−1.8");
    expect(term("Usable by agents")).toBe("10.2");
    expect(term("Left for builds")).toBe("2.2");
  });

  it("says in words why the queue is held, as the server reports it, and how long the next entry has waited", () => {
    // Room is left (2.2 cores), but not the 4 cores the head needs: held all the same.
    renderPage({ ...BUSY, held: { axis: "cpu", id: "a", kind: "room", left: 2200, needs: 4000 } });
    const pool = screen.getByRole("region", { name: "Processing pool" });
    const said = "Held: next in line needs 4 cores, 2.2 left";
    expect(within(pool).getByText(said)).toBeTruthy();
    expect(within(pool).getByText("Next in line has waited 1m")).toBeTruthy();
    // The headline is a polite status that changes only when the queue does.
    expect(within(pool).getByRole("status").textContent).toContain(said);
  });

  it("does not say held when the server says the queue moves, even with no room left", () => {
    renderPage({ ...BUSY, cpu: { ...BUSY.cpu, left: 0 } });
    expect(screen.queryByText(/^Held:/u)).toBeNull();
  });

  it("names the meter by its label alone, its value in words", () => {
    renderPage();
    const cpu = screen.getByRole("meter", { name: "CPU" });
    expect(cpu.textContent).toBe("");
    expect(cpu.getAttribute("aria-valuetext")).toBe("8 of 10.2 cores in use");
  });

  it("says when the Mac's load cannot be read and the pool counts estimates only", async () => {
    const declared = { ...BUSY.cpu, left: 3950, measured: null, other: 0 };
    renderPage({ ...BUSY, cpu: declared, source: "unsampled" });
    expect(screen.getByText("Can't read the Mac's load: figures are estimates")).toBeTruthy();
    expect(screen.getByRole("meter", { name: "CPU" }).getAttribute("aria-valuetext")).toBe(
      "6.3 of 10.2 cores in use",
    );
    await userEvent.click(screen.getByRole("button", { name: /^CPU/u }));
    expect(await screen.findByText("Builds from the queue")).toBeTruthy();
    expect(screen.queryByText(/just started/u)).toBeNull();
  });

  it("groups services and uncounted rows, and stops counting without killing, once asked", async () => {
    const { cancel, removeQueued, untrack } = renderPage({
      ...BUSY,
      entries: [
        entry({ command: "bun run dev", id: "srv", load: "none", running: false, service: true }),
        entry({ command: "vite", id: "u", running: true, untrackedBy: "user" }),
        entry({ command: "cargo build", id: "r", running: true }),
      ],
    });
    expect(screen.getByText("1 running · 0 queued · 1 service · 1 uncounted")).toBeTruthy();
    expect(screen.getByText("Uncounted")).toBeTruthy();
    // A service's stop is the kill; it offers no "stop counting" (it holds no slot).
    await userEvent.click(screen.getByRole("button", { name: "Actions for bun run dev" }));
    const stop = await screen.findByRole("menuitem", { name: "Stop service" });
    expect(screen.queryByRole("menuitem", { name: /^Stop counting/u })).toBeNull();
    await userEvent.click(stop);
    const dialog = await screen.findByRole("alertdialog", { name: "Stop the service?" });
    expect(cancel).not.toHaveBeenCalled();
    await userEvent.click(within(dialog).getByRole("button", { name: "Stop service" }));
    expect(cancel).toHaveBeenCalledWith(expect.objectContaining({ id: "srv" }));
    expect(removeQueued).not.toHaveBeenCalled();
    // A running build offers "stop counting", and asks first: the next build may start in its slot.
    await userEvent.click(screen.getByRole("button", { name: "Actions for cargo build" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: /^Stop counting/u }));
    expect(untrack).not.toHaveBeenCalled();
    expect(screen.getByText("Stop counting it?")).toBeTruthy();
    expect(screen.getByText(/next build in line may start in it/u)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Stop counting" }));
    expect(untrack).toHaveBeenCalledWith(expect.objectContaining({ id: "r" }));
  });

  it("says each sort in the View sheet in plain words", async () => {
    vi.stubGlobal("innerWidth", 390);
    renderPage();
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    const sorts = (await screen.findAllByRole("menuitemradio")).map((r) => r.textContent);
    expect(sorts).toContain("Asked by A to Z");
    expect(sorts).toContain("Asked by Z to A");
    expect(sorts.filter((s) => /ascending|descending/u.test(s ?? ""))).toEqual([]);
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
      "/settings?project=%2Ftest%2Fworkspace&section=host",
    );
    // The queue is off but the service still runs: it is listed and stoppable.
    expect(screen.getByRole("table")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Actions for bun run dev" })).toBeTruthy();
  });

  it("says on the load why it is what it is: the rank, or the launcher and the ranking's state", async () => {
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
    /** The tooltip on the load badge of the row running `command`. */
    const loadTip = async (command: string) => {
      const row = within(screen.getByRole("table", { name: "Processes" }))
        .getAllByRole("row")
        .find((r) => r.textContent?.includes(command));
      if (row === undefined) {
        throw new Error(`no row for ${command}`);
      }
      const load = within(row).getByText(LOAD_WORD.heavy);
      await userEvent.hover(load);
      const tip = (await screen.findByRole("tooltip")).textContent;
      await userEvent.unhover(load);
      await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
      return tip;
    };
    expect(await loadTip("bun test ./test")).toBe("test (package.json): the whole suite");
    expect(await loadTip("bun run e2e")).toBe(
      "Estimated from the command; this repository's commands are still being measured",
    );
    expect(await loadTip("cargo build")).toBe(
      "Estimated from the command; measuring this repository's commands failed (402 Payment Required)",
    );
    // Only the row whose measuring failed wears the small estimate marker.
    expect(screen.getAllByText("estimate")).toHaveLength(2);
  });

  it("keeps queued removal open when the entry moves to the Running group", async () => {
    const { cancel, removeQueued, update } = renderPage();
    await userEvent.click(screen.getByRole("button", { name: "Actions for biome check" }));
    expect(screen.queryByRole("menuitem", { name: "Kill process" })).toBeNull();
    await userEvent.click(await screen.findByRole("menuitem", { name: "Remove from queue" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Take it out of the queue?" });
    expect(within(dialog).getByText(/only if it is still queued/u)).toBeTruthy();
    update({
      ...BUSY,
      entries: BUSY.entries.map((row) =>
        row.id === "b" ? { ...row, position: 0, running: true } : row,
      ),
    });
    expect(screen.getByText("2 running · 1 queued")).toBeTruthy();
    await userEvent.click(within(dialog).getByRole("button", { name: "Remove from queue" }));
    expect(removeQueued).toHaveBeenCalledWith(expect.objectContaining({ id: "b", running: false }));
    expect(cancel).not.toHaveBeenCalled();
  });

  it("offers Stop counting on a running process only: on a queued one it would start it outside the budget", async () => {
    renderPage();
    await userEvent.click(screen.getByRole("button", { name: "Actions for biome check" }));
    expect(await screen.findByRole("menuitem", { name: "Remove from queue" })).toBeTruthy();
    expect(screen.queryByRole("menuitem", { name: /^Stop counting/u })).toBeNull();
  });

  it("puts Open chat in a row's menu when the row leads to the session's chat", async () => {
    renderPage();
    await userEvent.click(screen.getByRole("button", { name: "Actions for cargo nextest run" }));
    const chat = await screen.findByRole("menuitem", { name: "Open chat" });
    expect(chat.getAttribute("href")).toContain("/sessions/");
  });

  it("puts Open task in a row's menu, a link to its ticket's panel on Tasks, for a ticket of this workspace only", async () => {
    renderPage({
      ...BUSY,
      entries: [
        entry({ command: "here", id: "a" }),
        entry({ command: "there", id: "b", workspace: "/other/ws" }),
      ],
    });
    await userEvent.click(screen.getByRole("button", { name: "Actions for here" }));
    const task = await screen.findByRole("menuitem", { name: /^Open task/u });
    expect(task.getAttribute("href")).toBe(
      `/tasks?${new URLSearchParams({ project: PROJECT, task: "port-the-queue" }).toString()}`,
    );
    expect(task.textContent).toContain("BF: Port the queue");
    await userEvent.keyboard("{Escape}");
    // Another workspace's ticket is named, never linked: its panel lives under its own workspace.
    await userEvent.click(screen.getByRole("button", { name: "Actions for there" }));
    const menu = await screen.findByRole("menu");
    expect(within(menu).queryByRole("menuitem", { name: /^Open task/u })).toBeNull();
    expect(within(menu).getByText("Task BF: Port the queue")).toBeTruthy();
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
          // Another workspace's: its ticket is named here, as no Open task leads to it.
          workspace: "/other/ws",
        }),
      ],
    });
    await userEvent.click(
      screen.getByRole("button", { name: "Actions for bun test ./test --coverage" }),
    );
    const menu = await screen.findByRole("menu");
    expect(within(menu).getByText("bun test ./test --coverage")).toBeTruthy();
    expect(within(menu).getByText("in /repo/web")).toBeTruthy();
    expect(within(menu).getByText("Task BF: Port the queue")).toBeTruthy();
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

  it("sorted by state, puts what runs first, then the queue, then services, then uncounted rows", () => {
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
          entry({ command: "bun test foreign", id: "c", session: "Ann", workspace: "/other/ws" }),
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
    expect(marks).toEqual([
      "on fallback gpt-5: Anthropic answered 529",
      "on fallback gpt-5: Anthropic answered 529",
    ]);
  });
});
