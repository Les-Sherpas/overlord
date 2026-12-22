import type { PluginsView } from "@overlord/api/client/types.gen";
import type { OpenParam } from "@overlord/core/files/search";
import { screenRegistry } from "@overlord/core/plugins/registry";
import { describe, expect, it } from "vitest";
import {
  activeOf,
  browserIdOf,
  browserTabOf,
  canFill,
  type DockAction,
  type DockItem,
  type DockState,
  dockReducer,
  drawnWidth,
  FILE_HISTORY_LIMIT,
  foldsSidebarToFit,
  INITIAL,
  isBrowserTab,
  isPromptTab,
  isScreenTab,
  isTerminalTab,
  modeOf,
  persistedOf,
  promptSessionOf,
  restore,
  tabsOf,
  terminalIdOf,
  terminalTabOf,
  unfoldsSidebarOnClose,
  wantedWidthOf,
} from "./state";

const NONE = screenRegistry(undefined, []);
const A: OpenParam = { file: "/w/a.md", line: null };
const B: OpenParam = { file: "/w/b.md", line: null };
const C: OpenParam = { file: "/w/c.md", line: 4 };

const run = (actions: readonly DockAction[], from: DockState = INITIAL) =>
  actions.reduce(dockReducer, from);
const open = (o: OpenParam, mode: "column" | "sheet" = "column"): DockAction => ({
  mode,
  open: o,
  type: "open-file",
});
const TODO_1: DockItem = {
  channels: ["slack"],
  id: "t1",
  key: "todo:t1",
  kind: "todo",
  title: "Answer Bob",
};
const TODO_2: DockItem = { ...TODO_1, id: "t2", key: "todo:t2", title: "Review the PR" };
const TICKET_1: DockItem = {
  channels: [],
  id: "fix-login",
  key: "ticket:fix-login",
  kind: "ticket",
  title: "Fix the login redirect",
};
const openItem = (item: DockItem): DockAction => ({ item, mode: "column", type: "open-item" });
const url = (file: OpenParam | null, artifact: string | null = null): DockAction => ({
  artifact,
  file,
  mode: "column",
  type: "url",
});

describe("the Files tab's history", () => {
  it("replaces the shown file on each open, keeping the ones before for the back arrow", () => {
    const state = run([open(A), open(B), open(C)]);
    expect(state.files).toEqual({ cursor: 2, entries: [A, B, C] });
    expect(state.active).toBe("files");
  });

  it("walks back and forward without leaving the ends, and a new open drops what was ahead", () => {
    const back = run([open(A), open(B), { type: "file-back" }, { type: "file-back" }]);
    expect(back.files?.cursor).toBe(0);
    expect(run([{ type: "file-forward" }, { type: "file-forward" }], back).files?.cursor).toBe(1);
    expect(run([open(C)], back).files).toEqual({ cursor: 1, entries: [A, C] });
  });

  it("opens the same file twice as one entry, but the same file at another line as a new one", () => {
    expect(run([open(A), open(A)]).files?.entries).toEqual([A]);
    expect(run([open(C), open({ ...C, line: 9 })]).files?.entries).toHaveLength(2);
  });

  it(`remembers the last ${FILE_HISTORY_LIMIT} files`, () => {
    const many = Array.from({ length: FILE_HISTORY_LIMIT + 5 }, (_, i) =>
      open({ file: `/w/${i}`, line: null }),
    );
    const state = run(many);
    expect(state.files?.entries).toHaveLength(FILE_HISTORY_LIMIT);
    expect(state.files?.entries[0]?.file).toBe("/w/5");
    expect(state.files?.cursor).toBe(FILE_HISTORY_LIMIT - 1);
  });
});

describe("the URL's file and artifact", () => {
  it("moves the cursor when the URL names the entry before or after it (browser Back and Forward)", () => {
    const at = run([open(A), open(B), open(C)]);
    const back = run([url(B)], at);
    expect(back.files).toEqual({ cursor: 1, entries: [A, B, C] });
    expect(run([url(C)], back).files?.cursor).toBe(2);
  });

  it("takes a file it does not know as a new entry, revealing the Files tab", () => {
    const state = run([url(A)], { ...INITIAL, folded: true });
    expect(state.files).toEqual({ cursor: 0, entries: [A] });
    expect(state.active).toBe("files");
    expect(state.folded).toBe(false);
  });

  it("closes nothing when the URL stops naming a file: another page keeps the tab", () => {
    const at = run([open(A)]);
    expect(run([url(null)], at)).toBe(at);
  });

  it("opens an artifact the URL names in the Artifacts tab", () => {
    const state = run([url(null, "art-1")]);
    expect(state.artifact).toBe("art-1");
    expect(state.active).toBe("artifacts");
  });
});

describe("the tabs", () => {
  it("lists Dashboard, Files, the opened items in opening order, then Artifacts, each only while it has something", () => {
    expect(tabsOf(INITIAL, NONE)).toEqual(["dashboard"]);
    const all = run([
      open(A),
      openItem(TODO_1),
      openItem(TICKET_1),
      openItem(TODO_2),
      { id: "x", mode: "column", type: "open-artifact" },
    ]);
    expect(tabsOf(all, NONE)).toEqual([
      "dashboard",
      "files",
      "todo:t1",
      "ticket:fix-login",
      "todo:t2",
      "artifacts",
    ]);
  });

  it("opens the notification centre as the last tab, and closing it shows the Dashboard", () => {
    const state = run([
      { folded: true, type: "set-folded" },
      { mode: "column", type: "open-notifications" },
      open(A),
    ]);
    expect(tabsOf(state, NONE)).toEqual(["dashboard", "files", "notifications"]);
    const shown = run([{ fill: false, tab: "notifications", type: "activate" }], state);
    expect(shown.active).toBe("notifications");
    expect(shown.folded).toBe(false);
    const closed = run([{ type: "close-notifications" }], shown);
    expect(closed.active).toBe("dashboard");
    expect(tabsOf(closed, NONE)).toEqual(["dashboard", "files"]);
  });

  it("opens the centre in the sheet on a phone, and does not remember it across a reload", () => {
    const state = run([{ mode: "sheet", type: "open-notifications" }]);
    expect(state.sheetOpen).toBe(true);
    expect(restore(persistedOf(state)).notifications).toBe(false);
  });

  it("opens an item as a tab, shows it and unfolds the dock", () => {
    const state = run([{ folded: true, type: "set-folded" }, openItem(TODO_1)]);
    expect(state.active).toBe("todo:t1");
    expect(state.folded).toBe(false);
    expect(state.items).toEqual([TODO_1]);
  });

  it("opening an item that is open shows its tab and refreshes it, never a second tab", () => {
    const state = run([
      openItem(TODO_1),
      openItem(TODO_2),
      openItem({ ...TODO_1, title: "Renamed" }),
    ]);
    expect(state.items.map((item) => item.key)).toEqual(["todo:t1", "todo:t2"]);
    expect(state.items[0]?.title).toBe("Renamed");
    expect(state.active).toBe("todo:t1");
  });

  it("syncing an open item refreshes its title without showing its tab", () => {
    const state = run([
      openItem(TODO_1),
      openItem(TODO_2),
      { item: { ...TODO_1, title: "Renamed" }, type: "sync-item" },
    ]);
    expect(state.items[0]?.title).toBe("Renamed");
    expect(state.active).toBe("todo:t2");
    expect(run([{ item: TODO_1, type: "sync-item" }]).items).toEqual([]);
  });

  it("returns from a reader to the same item after it gets its saved identity", () => {
    const saved = { ...TODO_1, id: "saved", key: "todo:saved" } satisfies DockItem;
    const state = run([
      openItem(TODO_1),
      { foldSidebar: false, item: null, mode: "column", tab: "questions", type: "open-reader" },
      { item: saved, key: TODO_1.key, type: "replace-item" },
    ]);
    expect(state.active).toBe("questions");
    expect(state.items).toEqual([saved]);
    const closedReader = run([{ tab: "questions", type: "close-reader" }], state);
    expect(closedReader.active).toBe(saved.key);
  });

  it("closing the shown item tab shows the Dashboard; closing another leaves the shown one", () => {
    const both = run([openItem(TODO_1), openItem(TODO_2)]);
    const shown = run([{ key: "todo:t2", type: "close-item" }], both);
    expect(shown.active).toBe("dashboard");
    expect(shown.items.map((item) => item.key)).toEqual(["todo:t1"]);
    const other = run([{ key: "todo:t1", type: "close-item" }], both);
    expect(other.active).toBe("todo:t2");
  });

  it("dropping a kind closes its tabs and leaves the other kinds", () => {
    const state = run([
      openItem(TODO_1),
      openItem(TICKET_1),
      openItem(TODO_2),
      { kind: "todo", type: "drop-items" },
    ]);
    expect(state.items).toEqual([TICKET_1]);
    expect(state.active).toBe("dashboard");
    const kept = run([openItem(TODO_1), openItem(TICKET_1), { kind: "todo", type: "drop-items" }]);
    expect(kept.active).toBe("ticket:fix-login");
  });

  it("falls back to the Dashboard when the active tab left the strip", () => {
    const state = run([openItem(TODO_1)]);
    expect(activeOf(state, tabsOf(state, NONE))).toBe("todo:t1");
    expect(activeOf(state, tabsOf(INITIAL, NONE))).toBe("dashboard");
  });

  it("closing Files shows the Dashboard and forgets the history", () => {
    const state = run([open(A), open(B), { type: "close-files" }]);
    expect(state.files).toBeNull();
    expect(state.active).toBe("dashboard");
  });
});

describe("fold, sheet and Full screen", () => {
  it("opening in a sheet opens the sheet and leaves the column's fold alone", () => {
    const state = run([open(A, "sheet")], { ...INITIAL, folded: true });
    expect(state.sheetOpen).toBe(true);
    expect(state.folded).toBe(true);
  });

  it("offers Full screen only on Files and Artifacts, and leaves it on a tab without it or on a fold", () => {
    expect(run([{ fill: false, full: true, type: "set-full" }]).full).toBe(false);
    const full = run([open(A), { fill: true, full: true, type: "set-full" }]);
    expect(full.full).toBe(true);
    expect(run([{ fill: false, tab: "dashboard", type: "activate" }], full).full).toBe(false);
    expect(run([{ folded: true, type: "set-folded" }], full).full).toBe(false);
  });

  it("widening the frame closes the sheet; narrowing it opens nothing and leaves Full screen", () => {
    const sheet = { ...INITIAL, sheetOpen: true };
    expect(run([{ mode: "column", type: "fit" }], sheet).sheetOpen).toBe(false);
    const full = run([open(A), { fill: true, full: true, type: "set-full" }]);
    const narrowed = run([{ mode: "sheet", type: "fit" }], full);
    expect(narrowed.full).toBe(false);
    expect(narrowed.sheetOpen).toBe(false);
  });

  it("is a column from 960 px of frame, a sheet below it and always on a phone", () => {
    expect(modeOf(false, 960)).toBe("column");
    expect(modeOf(false, 959)).toBe("sheet");
    expect(modeOf(true, 2000)).toBe("sheet");
    expect(modeOf(false, null)).toBe("column");
  });

  it("draws the width between 320 px and what leaves the page 400 px, 384 px until set", () => {
    expect(drawnWidth(null, 1400)).toBe(384);
    expect(drawnWidth(900, 1000)).toBe(600);
    expect(drawnWidth(100, 1400)).toBe(320);
    expect(drawnWidth(500, null)).toBe(500);
  });
});

describe("what a reload restores", () => {
  it("keeps the fold, the width, the files and the artifact, and shows the tab that was active", () => {
    const state = run([
      open(A),
      { id: "x", mode: "column", type: "open-artifact" },
      { type: "set-width", width: 450.4 },
      { folded: true, type: "set-folded" },
      { fill: true, full: true, type: "set-full" },
    ]);
    const back = restore(persistedOf(state));
    expect(back).toEqual({ ...state, full: false, sheetOpen: false, width: 450 });
  });

  it("restores an item tab as the Dashboard, its page being gone", () => {
    const item = run([openItem(TODO_1)]);
    expect(restore(persistedOf(item)).active).toBe("dashboard");
  });

  it("reads a stored `brief` active tab as the Dashboard", () => {
    const stored = JSON.stringify({
      active: "brief",
      artifact: null,
      files: null,
      folded: false,
      screens: { open: [], order: [] },
      v: 2,
      width: null,
    });
    expect(restore(stored).active).toBe("dashboard");
  });

  it("starts from the defaults when nothing or garbage was stored", () => {
    expect(restore(null)).toBe(INITIAL);
    expect(restore("{")).toBe(INITIAL);
    expect(restore(JSON.stringify({ v: 2 }))).toBe(INITIAL);
    expect(
      restore(
        JSON.stringify({
          active: "files",
          artifact: null,
          files: { cursor: 3, entries: [A] },
          folded: false,
          v: 1,
          width: null,
        }),
      ),
    ).toBe(INITIAL);
  });
});

describe("server-browser tabs", () => {
  const PAGE = { id: "T1", key: browserTabOf("T1"), title: "Docs" } as const;
  const OTHER = { id: "T2", key: browserTabOf("T2"), title: "Login" } as const;
  const openPage = (browser = PAGE, mode: "column" | "sheet" = "column"): DockAction => ({
    browser,
    mode,
    type: "open-browser",
  });

  it("opens one tab per page, after the terminals, shows it and unfolds the dock", () => {
    const state = run([openPage(), openPage(OTHER)], { ...INITIAL, folded: true });
    expect(state.active).toBe("browser:T2");
    expect(state.folded).toBe(false);
    expect(
      tabsOf(
        run([
          {
            mode: "column",
            terminal: { id: "a", key: terminalTabOf("a"), title: "sh" },
            type: "open-terminal",
          },
          openPage(),
        ]),
        NONE,
      ),
    ).toEqual(["dashboard", "terminal:a", "browser:T1"]);
  });

  it("shows an open page again rather than doubling it, and refreshes its title", () => {
    const state = run([openPage(), openPage(OTHER), openPage({ ...PAGE, title: "Docs v2" })]);
    expect(state.browsers.map((b) => [b.id, b.title])).toEqual([
      ["T1", "Docs v2"],
      ["T2", "Login"],
    ]);
    expect(state.active).toBe("browser:T1");
  });

  it("opens the sheet on a phone", () => {
    expect(run([openPage(PAGE, "sheet")]).sheetOpen).toBe(true);
  });

  it("syncs a title without showing the tab, and ignores a tab that is not open", () => {
    const state = run([openPage(), openPage(OTHER)]);
    const synced = dockReducer(state, {
      browser: { ...PAGE, title: "Docs · Intro" },
      type: "sync-browser",
    });
    expect(synced.browsers[0]?.title).toBe("Docs · Intro");
    expect(synced.active).toBe("browser:T2");
    const closed = dockReducer(state, { key: "browser:T1", type: "close-browser" });
    expect(dockReducer(closed, { browser: PAGE, type: "sync-browser" })).toBe(closed);
    expect(dockReducer(state, { browser: PAGE, type: "sync-browser" })).toBe(state);
  });

  it("closes the shown tab to the Dashboard and another without moving the shown one", () => {
    const both = run([openPage(), openPage(OTHER)]);
    expect(dockReducer(both, { key: "browser:T2", type: "close-browser" }).active).toBe(
      "dashboard",
    );
    const other = dockReducer(both, { key: "browser:T1", type: "close-browser" });
    expect(other.active).toBe("browser:T2");
    expect(other.browsers.map((b) => b.id)).toEqual(["T2"]);
  });

  it("is not remembered across a reload: a page's id means nothing after the host restarts", () => {
    const state = run([openPage()]);
    expect(JSON.parse(persistedOf(state))).not.toHaveProperty("browsers");
    const back = restore(persistedOf(state));
    expect(back.browsers).toEqual([]);
    expect(back.active).toBe("dashboard");
  });

  it("tells a browser tab from the others and reads its id", () => {
    expect(isBrowserTab("browser:T1")).toBe(true);
    expect(isBrowserTab("terminal:browser")).toBe(false);
    expect(browserIdOf("browser:T1")).toBe("T1");
  });
});

describe("terminal tabs", () => {
  const SHELL = { id: "ab12", key: terminalTabOf("ab12"), title: "fix-login" } as const;
  const SHELL_2 = { id: "cd34", key: terminalTabOf("cd34"), title: "Ann" } as const;
  const openShell = (terminal = SHELL, mode: "column" | "sheet" = "column"): DockAction => ({
    mode,
    terminal,
    type: "open-terminal",
  });

  it("opens one tab per shell, after the items and before Artifacts, and shows it", () => {
    const state = run([openItem(TODO_1), openShell(), openShell(SHELL_2)]);
    expect(state.active).toBe("terminal:cd34");
    expect(tabsOf({ ...state, artifact: "a1" }, NONE)).toEqual([
      "dashboard",
      "todo:t1",
      "terminal:ab12",
      "terminal:cd34",
      "artifacts",
    ]);
  });

  it("shows a shell that is already open instead of doubling its tab", () => {
    const state = run([openShell(), openShell(SHELL_2), openShell()]);
    expect(state.terminals).toHaveLength(2);
    expect(state.active).toBe("terminal:ab12");
  });

  it("unfolds the column, or opens the sheet, for a new shell", () => {
    expect(run([{ folded: true, type: "set-folded" }, openShell()]).folded).toBe(false);
    expect(run([openShell(SHELL, "sheet")]).sheetOpen).toBe(true);
  });

  it("closing the shown shell shows the Dashboard; closing another leaves the shown tab", () => {
    const both = run([openShell(), openShell(SHELL_2)]);
    expect(dockReducer(both, { key: "terminal:cd34", type: "close-terminal" }).active).toBe(
      "dashboard",
    );
    const other = dockReducer(both, { key: "terminal:ab12", type: "close-terminal" });
    expect(other.active).toBe("terminal:cd34");
    expect(other.terminals.map((t) => t.id)).toEqual(["cd34"]);
  });

  it("remembers its shells across a reload and lands on the one that was shown", () => {
    const state = run([
      openShell(),
      openShell(SHELL_2),
      { fill: false, tab: "terminal:ab12", type: "activate" },
    ]);
    const back = restore(persistedOf(state));
    expect(back.terminals).toEqual(state.terminals);
    expect(back.active).toBe("terminal:ab12");
  });

  it("restores a shell once, even when storage repeats it", () => {
    const stored = JSON.parse(persistedOf(run([openShell()])));
    stored.terminals = [...stored.terminals, ...stored.terminals];
    expect(restore(JSON.stringify(stored)).terminals.map((t) => t.id)).toEqual(["ab12"]);
  });

  it("tells a terminal tab from the others and reads its id", () => {
    expect(isTerminalTab("terminal:ab12")).toBe(true);
    expect(isTerminalTab("ticket:terminal")).toBe(false);
    expect(terminalIdOf("terminal:ab12")).toBe("ab12");
  });

  it("restores a dock stored before terminals existed", () => {
    const old = JSON.stringify({
      active: "dashboard",
      artifact: null,
      files: null,
      folded: false,
      v: 1,
      width: null,
    });
    expect(restore(old).terminals).toEqual([]);
  });
});

describe("prompt tabs", () => {
  const openPrompt = (session: string, mode: "column" | "sheet" = "column"): DockAction => ({
    mode,
    session,
    type: "open-prompt",
  });

  it("opens one tab per session, after the terminals, shows it, and offers Full screen", () => {
    const state = run([openPrompt("Ann"), openPrompt("Bob"), openPrompt("Ann")]);
    expect(state.prompts).toEqual(["Ann", "Bob"]);
    expect(state.active).toBe("prompt:Ann");
    expect(tabsOf({ ...state, artifact: "a1" }, NONE)).toEqual([
      "dashboard",
      "prompt:Ann",
      "prompt:Bob",
      "artifacts",
    ]);
    expect(canFill("prompt:Ann", NONE)).toBe(true);
    expect(run([openPrompt("Ann", "sheet")]).sheetOpen).toBe(true);
  });

  it("keeps Full screen when closing a background prompt but leaves it when closing the shown prompt", () => {
    const both = run([
      openPrompt("Ann"),
      openPrompt("Bob"),
      { fill: true, full: true, type: "set-full" },
    ]);
    const other = dockReducer(both, { key: "prompt:Ann", type: "close-prompt" });
    expect(other).toMatchObject({ active: "prompt:Bob", full: true, prompts: ["Bob"] });

    const closed = dockReducer(other, { key: "prompt:Bob", type: "close-prompt" });
    expect(closed).toMatchObject({ active: "dashboard", full: false, prompts: [] });
  });

  it("remembers its sessions across a reload, once each, and a dock stored before them has none", () => {
    const state = run([openPrompt("Ann"), openPrompt("Bob")]);
    const stored = JSON.parse(persistedOf(state));
    stored.prompts = [...stored.prompts, "Ann"];
    const back = restore(JSON.stringify(stored));
    expect(back.prompts).toEqual(["Ann", "Bob"]);
    expect(back.active).toBe("prompt:Bob");
    delete stored.prompts;
    expect(restore(JSON.stringify(stored)).prompts).toEqual([]);
  });

  it("tells a prompt tab from the others and reads its session", () => {
    expect(isPromptTab("prompt:Ann")).toBe(true);
    expect(isPromptTab("ticket:prompt")).toBe(false);
    expect(promptSessionOf("prompt:Ann-2ea1")).toBe("Ann-2ea1");
  });
});

describe("plugin screen tabs", () => {
  const screen = (id: string, order: number, placement: "resident" | "launcher", fill = false) => ({
    fill,
    icon: "puzzle" as const,
    id,
    order,
    placement,
    title: id,
  });
  const VIEW: PluginsView = {
    overlord_version: "10.1.0",
    plugins_enabled: true,
    plugins: [
      {
        description: null,
        enabled: true,
        id: "p@m",
        name: "p",
        shown: true,
        source: { kind: "marketplace", marketplace: "m" },
        screens: [
          screen("b", 20, "resident", true),
          screen("a", 20, "resident"),
          screen("l", 1, "launcher"),
        ],
        state: { kind: "ok" },
        version: "1.0.0",
      },
    ],
  };
  const REGISTRY = screenRegistry(VIEW, []);
  const LAUNCHER = "screen:p@m/l";

  it("lists resident screens after Files and before the items, and a launcher screen only once opened", () => {
    const state = run([open(A), openItem(TODO_1)]);
    expect(tabsOf(state, REGISTRY)).toEqual([
      "dashboard",
      "files",
      "screen:p@m/a",
      "screen:p@m/b",
      "todo:t1",
    ]);
    const opened = run(
      [{ fill: false, key: LAUNCHER, mode: "column", type: "open-screen" }],
      state,
    );
    expect(opened.active).toBe(LAUNCHER);
    expect(tabsOf(opened, REGISTRY)).toContain(LAUNCHER);
    expect(tabsOf(opened, REGISTRY).indexOf(LAUNCHER)).toBeLessThan(
      tabsOf(opened, REGISTRY).indexOf("todo:t1"),
    );
  });

  it("closes a launcher screen and shows the Dashboard; opening it twice keeps one tab", () => {
    const open2 = { fill: false, key: LAUNCHER, mode: "column", type: "open-screen" } as const;
    const state = run([open2, open2]);
    expect(state.screens.open).toEqual([LAUNCHER]);
    const closed = run([{ key: LAUNCHER, type: "close-screen" }], state);
    expect(closed.active).toBe("dashboard");
    expect(closed.screens.open).toEqual([]);
  });

  it("offers Full screen on a screen whose entry says fill, and not on another", () => {
    expect(canFill("screen:p@m/b", REGISTRY)).toBe(true);
    expect(canFill("screen:p@m/a", REGISTRY)).toBe(false);
    expect(canFill("screen:gone@m/x", REGISTRY)).toBe(false);
    expect(canFill("files", REGISTRY)).toBe(true);
    expect(canFill("dashboard", REGISTRY)).toBe(false);
    const full = run([
      { fill: true, key: "screen:p@m/b", mode: "column", type: "open-screen" },
      { fill: true, full: true, type: "set-full" },
    ]);
    expect(full.full).toBe(true);
    expect(run([{ fill: false, tab: "screen:p@m/a", type: "activate" }], full).full).toBe(false);
  });

  it("keeps a screen's badge and sub-title apart, and replaces each on a new value", () => {
    const state = run([
      { badge: { count: 3, label: "notes" }, key: "screen:p@m/a", type: "set-screen-badge" },
      { key: "screen:p@m/a", text: "Today", type: "set-screen-subtitle" },
    ]);
    expect(state.screenStatus["screen:p@m/a"]).toEqual({
      badge: { count: 3, label: "notes" },
      subtitle: "Today",
    });
    const cleared = run([{ badge: null, key: "screen:p@m/a", type: "set-screen-badge" }], state);
    expect(cleared.screenStatus["screen:p@m/a"]).toEqual({ badge: null, subtitle: "Today" });
  });

  it("drops what a plugin that is gone left: its open tab, its order, its status, and the active tab", () => {
    const state = run([
      { fill: false, key: LAUNCHER, mode: "column", type: "open-screen" },
      { badge: null, key: LAUNCHER, type: "set-screen-badge" },
    ]);
    const pruned = run([{ live: ["screen:p@m/a"], type: "prune-screens" }], {
      ...state,
      screens: { open: [LAUNCHER], order: [LAUNCHER, "screen:p@m/a"] },
    });
    expect(pruned.screens).toEqual({ open: [], order: ["screen:p@m/a"] });
    expect(pruned.screenStatus).toEqual({});
    expect(pruned.active).toBe("dashboard");
  });

  it("sorts resident screens by the user's order first, then the plugin's order, then the title", () => {
    const sorted = screenRegistry(VIEW, ["screen:p@m/b"]);
    expect(sorted.resident.map((entry) => entry.key)).toEqual(["screen:p@m/b", "screen:p@m/a"]);
  });

  it("stores the screens in v2, keeps the shown screen across a reload, and reads a v1 state with none", () => {
    const state = run([
      { fill: false, key: LAUNCHER, mode: "column", type: "open-screen" },
      { fill: false, tab: "screen:p@m/a", type: "activate" },
    ]);
    const stored = JSON.parse(persistedOf(state));
    expect(stored.v).toBe(2);
    expect(stored.screens).toEqual({ open: [LAUNCHER], order: [] });
    const back = restore(persistedOf(state));
    expect(back.screens.open).toEqual([LAUNCHER]);
    expect(back.active).toBe("screen:p@m/a");
    const v1 = JSON.stringify({
      active: "dashboard",
      artifact: null,
      files: null,
      folded: false,
      v: 1,
      width: null,
    });
    expect(restore(v1).screens).toEqual({ open: [], order: [] });
    expect(JSON.parse(persistedOf(restore(v1))).v).toBe(2);
  });

  it("refuses a stored screen key that is not a screen tab", () => {
    const bad = JSON.stringify({
      active: "dashboard",
      artifact: null,
      files: null,
      folded: false,
      screens: { open: ["brief"], order: [] },
      v: 2,
      width: null,
    });
    expect(restore(bad)).toBe(INITIAL);
    expect(isScreenTab("screen:x/y")).toBe(true);
    expect(isScreenTab("todo:screen:x")).toBe(false);
  });
});

describe("pruning screens that are all live", () => {
  it("returns the state itself, so the dock's prune on each registry change settles", () => {
    const state = run([{ fill: false, key: "screen:p@m/l", mode: "column", type: "open-screen" }]);
    expect(dockReducer(state, { live: ["screen:p@m/l"], type: "prune-screens" })).toBe(state);
  });
});

describe("reader tabs (Questions and Blockers)", () => {
  const openReader = (
    tab: "questions" | "blockers",
    item: string | null = null,
    extra: { foldSidebar?: boolean; mode?: "column" | "sheet" } = {},
  ): DockAction => ({
    foldSidebar: extra.foldSidebar ?? false,
    item,
    mode: extra.mode ?? "column",
    tab,
    type: "open-reader",
  });

  it("opens at the list, or at an entry's reader, and shows the tab in the strip", () => {
    const list = run([openReader("questions")]);
    expect(list.readers.questions).toEqual({ filter: "", item: null, scroll: 0, view: "list" });
    expect(list.active).toBe("questions");
    expect(tabsOf(list, NONE)).toContain("questions");
    const reader = run([openReader("blockers", "B7")]);
    expect(reader.readers.blockers).toMatchObject({ item: "B7", view: "reader" });
  });

  it("opening again at the list keeps the cursor, and at another entry moves to its reader", () => {
    const state = run([
      openReader("questions", "ask:1"),
      {
        patch: { item: "ask:1", scroll: 40, view: "list" },
        tab: "questions",
        type: "set-reader-place",
      },
      openReader("questions"),
    ]);
    expect(state.readers.questions).toMatchObject({ item: "ask:1", scroll: 40, view: "list" });
    expect(run([openReader("questions", "ask:2")], state).readers.questions).toMatchObject({
      item: "ask:2",
      view: "reader",
    });
  });

  it("closing puts back the tab, the fold and the sheet the dock had", () => {
    const before = run([open(A), { folded: true, type: "set-folded" }]);
    const closed = run(
      [openReader("questions"), { tab: "questions", type: "close-reader" }],
      before,
    );
    expect(closed.active).toBe("files");
    expect(closed.folded).toBe(true);
    expect(closed.readers).toEqual({});
    expect(closed.readerReturn).toBeNull();
  });

  it("remembers the dock it found once: a second reader tab does not overwrite it", () => {
    const state = run([openReader("questions"), openReader("blockers")], run([open(A)]));
    expect(state.readerReturn?.active).toBe("files");
    const back = run([{ tab: "blockers", type: "close-reader" }], state);
    expect(back.active).toBe("files");
    expect(back.readers.questions).toBeDefined();
  });

  it("closing a tab that is not showing leaves the active one", () => {
    const state = run([openReader("questions"), openReader("blockers")]);
    const after = run([{ tab: "questions", type: "close-reader" }], state);
    expect(after.active).toBe("blockers");
    expect(after.readerReturn).not.toBeNull();
  });

  it("gives the sidebar back only when the last reader tab closes", () => {
    const state = run([
      openReader("questions", null, { foldSidebar: true }),
      openReader("blockers"),
    ]);
    expect(unfoldsSidebarOnClose(state, "questions")).toBe(false);
    const one = run([{ tab: "questions", type: "close-reader" }], state);
    expect(unfoldsSidebarOnClose(one, "blockers")).toBe(true);
    expect(unfoldsSidebarOnClose(INITIAL, "blockers")).toBe(false);
  });

  it("folds the sidebar only on a desk frame it brings to 960 px, never on a phone or a frame it cannot save", () => {
    expect(foldsSidebarToFit(false, 768, 208)).toBe(true);
    expect(foldsSidebarToFit(false, 700, 208)).toBe(false);
    expect(foldsSidebarToFit(false, 1000, 208)).toBe(false);
    expect(foldsSidebarToFit(true, 768, 208)).toBe(false);
    expect(foldsSidebarToFit(false, null, 208)).toBe(false);
  });

  it("keeps a width of its own: a drag on a reader tab leaves the Dashboard's width", () => {
    const state = run([{ type: "set-width", width: 500 }, openReader("questions")]);
    expect(wantedWidthOf(state)).toBe(600);
    const dragged = run([{ type: "set-width", width: 640.4 }], state);
    expect(dragged.width).toBe(500);
    expect(dragged.readingWidth).toBe(640);
    expect(wantedWidthOf(dragged)).toBe(640);
    const closed = run([{ tab: "questions", type: "close-reader" }], dragged);
    expect(wantedWidthOf(closed)).toBe(500);
  });

  it("holds the reading width off the page like any width", () => {
    expect(drawnWidth(wantedWidthOf(run([openReader("questions")])), 1000)).toBe(600);
    expect(drawnWidth(900, 1000)).toBe(600);
  });

  it("persists the reading width but not the tab: a reload returns to the dock it took over", () => {
    const state = run([
      open(A),
      { folded: true, type: "set-folded" },
      openReader("questions"),
      { type: "set-width", width: 640 },
    ]);
    const stored = JSON.parse(persistedOf(state));
    expect(stored).toMatchObject({ active: "files", folded: true, readingWidth: 640 });
    const back = restore(persistedOf(state));
    expect(back.readers).toEqual({});
    expect(back.readingWidth).toBe(640);
    expect(restore(JSON.stringify({ ...stored, active: "questions" })).active).toBe("dashboard");
  });

  it("reads storage written before the reading width as none", () => {
    const old = JSON.stringify({
      active: "dashboard",
      artifact: null,
      files: null,
      folded: false,
      v: 2,
      width: 420,
    });
    expect(restore(old)).toMatchObject({ readingWidth: null, width: 420 });
  });

  it("moves within an open tab only, and a place set to what it is leaves the state itself", () => {
    const state = run([openReader("questions")]);
    const same = run([{ patch: { scroll: 0 }, tab: "questions", type: "set-reader-place" }], state);
    expect(same).toBe(state);
    expect(
      run([{ patch: { filter: "x" }, tab: "blockers", type: "set-reader-place" }], state),
    ).toBe(state);
    expect(
      run([{ patch: { filter: "x" }, tab: "questions", type: "set-reader-place" }], state).readers
        .questions?.filter,
    ).toBe("x");
  });
});
