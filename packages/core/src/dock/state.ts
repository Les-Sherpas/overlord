/**
 * The dock's state and every rule that changes it, as pure functions: no React, no storage, no router. `DockProvider`
 * holds one `DockState` in a reducer, persists `persistedOf(state)` per workspace, and feeds the URL into `url`.
 * The rules are pinned by `state.test.ts`.
 */

import type { OpenParam } from "@overlord/core/files/search";
import { type ScreenRegistry, screenRegistry } from "@overlord/core/plugins/registry";
import { z } from "zod";
import {
  isReaderTab,
  LIST_PLACE,
  READER_TABS,
  READING_WIDTH_PX,
  type ReaderPlace,
  type ReaderTab,
} from "./readers";

/** What a list page opens beside its table: one tab per opened item, keyed `<kind>:<id>`. */
export type ItemKind = "todo" | "ticket" | "schedule";
export type ItemTab = `${ItemKind}:${string}`;

/** One opened item's tab. `channels` are the sources a todo cites (its tab's icons); empty, the kind's own icon shows. */
export type DockItem = {
  readonly key: ItemTab;
  readonly kind: ItemKind;
  readonly id: string;
  readonly title: string;
  readonly channels: readonly string[];
};

export function itemTabOf(kind: ItemKind, id: string): ItemTab {
  return `${kind}:${id}`;
}

/** A terminal's tab, keyed `terminal:<id>`: the user's shell (`@overlord/api/terminal/terminal`), owned by no page. */
export type TerminalTab = `terminal:${string}`;

export type DockTerminal = {
  readonly key: TerminalTab;
  readonly id: string;
  readonly title: string;
};

const TERMINAL_PREFIX = "terminal:";

export function terminalTabOf(id: string): TerminalTab {
  return `${TERMINAL_PREFIX}${id}`;
}

export function isTerminalTab(tab: Tab): tab is TerminalTab {
  return tab.startsWith(TERMINAL_PREFIX);
}

/** The terminal id a terminal tab shows. */
export function terminalIdOf(tab: TerminalTab): string {
  return tab.slice(TERMINAL_PREFIX.length);
}

/** A server-browser tab's live view, keyed `browser:<id>`: opened from the Browser page, owned by no page. */
export type BrowserTab = `browser:${string}`;

export type DockBrowser = {
  readonly key: BrowserTab;
  readonly id: string;
  readonly title: string;
};

const BROWSER_PREFIX = "browser:";

export function browserTabOf(id: string): BrowserTab {
  return `${BROWSER_PREFIX}${id}`;
}

export function isBrowserTab(tab: Tab): tab is BrowserTab {
  return tab.startsWith(BROWSER_PREFIX);
}

/** The server-browser tab id a browser tab shows. */
export function browserIdOf(tab: BrowserTab): string {
  return tab.slice(BROWSER_PREFIX.length);
}

/** A live session's system prompt tab, keyed `prompt:<session>`, owned by no page. */
export type PromptTab = `prompt:${string}`;

const PROMPT_PREFIX = "prompt:";

export function promptTabOf(session: string): PromptTab {
  return `${PROMPT_PREFIX}${session}`;
}

export function isPromptTab(tab: Tab): tab is PromptTab {
  return tab.startsWith(PROMPT_PREFIX);
}

/** The session a prompt tab shows. */
export function promptSessionOf(tab: PromptTab): string {
  return tab.slice(PROMPT_PREFIX.length);
}

/** A plugin screen's tab, keyed `screen:<plugin id>/<screen id>` (`ScreenRegistry`). */
export type ScreenTab = `screen:${string}`;

export type Tab =
  | "dashboard"
  | "files"
  | "artifacts"
  | "notifications"
  | ItemTab
  | TerminalTab
  | BrowserTab
  | PromptTab
  | ScreenTab
  | ReaderTab;

export function isScreenTab(tab: string): tab is ScreenTab {
  return tab.startsWith("screen:");
}

/** The item a tab shows; null for Dashboard, Files, Artifacts, Notifications and a terminal. */
export function itemOf(state: DockState, tab: Tab): DockItem | null {
  return state.items.find((item) => item.key === tab) ?? null;
}

/** The terminal a tab shows; null for any other tab. */
export function terminalOf(state: DockState, tab: Tab): DockTerminal | null {
  return state.terminals.find((terminal) => terminal.key === tab) ?? null;
}

/** The server-browser tab a tab shows; null for any other tab. */
export function browserOf(state: DockState, tab: Tab): DockBrowser | null {
  return state.browsers.find((browser) => browser.key === tab) ?? null;
}

/** How the dock shows: a column beside the page, or a sheet over it (a phone, or a frame narrower than `DOCK_FITS_PX`). */
export type DockMode = "column" | "sheet";

/** The files opened in the Files tab, oldest first, and which one shows. */
export type FileHistory = { readonly entries: readonly OpenParam[]; readonly cursor: number };

/** A screen's badge as its frame set it: a count (null for none) and the words a screen reader says with it. */
export type ScreenBadge = { readonly count: number | null; readonly label: string };
/** What a screen's frame set: its badge and sub-title. */
export type ScreenStatus = { readonly badge: ScreenBadge | null; readonly subtitle: string | null };

export type DockState = {
  /** The column is folded; persisted. Meaningless in a sheet. */
  readonly folded: boolean;
  /** The column's width in pixels, null until the user drags it; persisted. */
  readonly width: number | null;
  /** The tab shown; persisted. An item tab is restored as `dashboard`: its page is gone after a reload. */
  readonly active: Tab;
  /** The Files tab's history; null while no file was opened; persisted. */
  readonly files: FileHistory | null;
  /** The artifact in the Artifacts tab; null while none was opened; persisted. */
  readonly artifact: string | null;
  /** The notification centre has its tab open; not persisted. */
  readonly notifications: boolean;
  /** The items opened beside a list page, oldest first; never persisted. */
  readonly items: readonly DockItem[];
  /** The terminals opened, oldest first; persisted, so a reload attaches to their shells again. */
  readonly terminals: readonly DockTerminal[];
  /** The server-browser tabs opened, oldest first; never persisted: a tab's id means nothing once the host restarts. */
  readonly browsers: readonly DockBrowser[];
  /** The sessions whose system prompt has a tab, oldest first; persisted, a reload reads each again. */
  readonly prompts: readonly string[];
  /** The dock covers the page column (Files, Artifacts, a prompt and a screen that asks for it only). Not persisted. */
  readonly full: boolean;
  /** The sheet is open. Starts closed, never persisted, never opened by a resize. */
  readonly sheetOpen: boolean;
  /** The plugin screens opened from the + menu, oldest first, and the user's order of resident screens; persisted. */
  readonly screens: { readonly open: readonly ScreenTab[]; readonly order: readonly ScreenTab[] };
  /** The badge and sub-title each screen's frame set; kept across the frame's unmount, never persisted. */
  readonly screenStatus: Readonly<Partial<Record<ScreenTab, ScreenStatus>>>;
  /** The width the two reader tabs share, null until the user drags it on one of them; persisted beside `width`. */
  readonly readingWidth: number | null;
  /** Each open reader tab's place (list or reader, cursor, scroll, filter); a tab is open while it has one. Never persisted. */
  readonly readers: Readonly<Partial<Record<ReaderTab, ReaderPlace>>>;
  /** What the dock showed before a reader tab took it, put back when that tab closes; null while none is open. Never persisted. */
  readonly readerReturn: ReaderReturn | null;
};

/** What `open-reader` remembers of the dock it found, for `close-reader` to put back. */
export type ReaderReturn = {
  readonly active: Tab;
  readonly folded: boolean;
  readonly sheetOpen: boolean;
  readonly full: boolean;
  /** Opening folded the app sidebar to its icon rail: it is unfolded again when the last reader tab closes. */
  readonly sidebarFolded: boolean;
};

export type DockAction =
  | { readonly type: "open-file"; readonly open: OpenParam; readonly mode: DockMode }
  | { readonly type: "file-back" }
  | { readonly type: "file-forward" }
  | { readonly type: "close-files" }
  | { readonly type: "open-artifact"; readonly id: string; readonly mode: DockMode }
  | { readonly type: "close-artifacts" }
  | { readonly type: "open-notifications"; readonly mode: DockMode }
  | { readonly type: "close-notifications" }
  /** The URL carries (or stopped carrying) a file and an artifact: take in what differs, never close a tab. */
  | {
      readonly type: "url";
      readonly file: OpenParam | null;
      readonly artifact: string | null;
      readonly mode: DockMode;
    }
  | { readonly type: "activate"; readonly tab: Tab; readonly fill: boolean }
  /** Opens `item`'s tab and shows it, or, when it is open, refreshes its title and shows it. */
  | { readonly type: "open-item"; readonly item: DockItem; readonly mode: DockMode }
  /** Refreshes an open item's title and icons; shows nothing. */
  | { readonly type: "sync-item"; readonly item: DockItem }
  /** Gives an open item its saved identity without changing dock visibility or taking focus. */
  | { readonly type: "replace-item"; readonly key: ItemTab; readonly item: DockItem }
  | { readonly type: "close-item"; readonly key: ItemTab }
  /** The page that opened items of `kind` is gone: its tabs go with it. */
  | { readonly type: "drop-items"; readonly kind: ItemKind }
  /** Opens a terminal's tab and shows it. */
  | { readonly type: "open-terminal"; readonly terminal: DockTerminal; readonly mode: DockMode }
  | { readonly type: "close-terminal"; readonly key: TerminalTab }
  /** Opens a server-browser tab and shows it, or, when open, refreshes its title and shows it. */
  | { readonly type: "open-browser"; readonly browser: DockBrowser; readonly mode: DockMode }
  /** Refreshes an open server-browser tab's title; shows nothing. */
  | { readonly type: "sync-browser"; readonly browser: DockBrowser }
  | { readonly type: "close-browser"; readonly key: BrowserTab }
  /** Opens `session`'s system prompt tab, or shows it when open. */
  | { readonly type: "open-prompt"; readonly session: string; readonly mode: DockMode }
  | { readonly type: "close-prompt"; readonly key: PromptTab }
  | { readonly type: "set-folded"; readonly folded: boolean }
  | { readonly type: "set-sheet"; readonly open: boolean }
  | { readonly type: "set-width"; readonly width: number }
  | { readonly type: "set-full"; readonly full: boolean; readonly fill: boolean }
  | { readonly type: "fit"; readonly mode: DockMode }
  | {
      readonly type: "open-screen";
      readonly key: ScreenTab;
      readonly mode: DockMode;
      readonly fill: boolean;
    }
  | { readonly type: "close-screen"; readonly key: ScreenTab }
  | {
      readonly type: "set-screen-badge";
      readonly key: ScreenTab;
      readonly badge: ScreenBadge | null;
    }
  | { readonly type: "set-screen-subtitle"; readonly key: ScreenTab; readonly text: string | null }
  /**
   * Opens reader tab `tab` and shows it: at `item`'s reader, or at its list (cursor kept) when `item` is null. The dock
   * it found is remembered unless a reader tab already showed. `foldSidebar`: the caller folds the app sidebar to its
   * icon rail so the frame fits a column, so the dock is revealed as the column it is about to become.
   */
  | {
      readonly type: "open-reader";
      readonly tab: ReaderTab;
      readonly item: string | null;
      readonly mode: DockMode;
      readonly foldSidebar: boolean;
    }
  /** Closes reader tab `tab`; when it showed, the dock remembered by `open-reader` comes back. */
  | { readonly type: "close-reader"; readonly tab: ReaderTab }
  /** Moves within an open reader tab: list or reader, cursor, scroll, filter. */
  | {
      readonly type: "set-reader-place";
      readonly tab: ReaderTab;
      readonly patch: Partial<ReaderPlace>;
    }
  /** The plugins loaded now: a screen tab none of them names is dropped. */
  | { readonly type: "prune-screens"; readonly live: readonly ScreenTab[] };

/** The frame (page column and dock together) at least this wide: the dock is a column; narrower, a sheet. */
export const DOCK_FITS_PX = 960;
export const DEFAULT_WIDTH_PX = 384;
export const MIN_WIDTH_PX = 320;
/** The page keeps at least this much beside a column. */
export const PAGE_MIN_PX = 400;
/** The files the Files tab remembers for its back arrow. */
export const FILE_HISTORY_LIMIT = 50;

export const INITIAL: DockState = {
  active: "dashboard",
  artifact: null,
  browsers: [],
  files: null,
  folded: false,
  full: false,
  items: [],
  notifications: false,
  prompts: [],
  screens: { open: [], order: [] },
  readerReturn: null,
  readers: {},
  readingWidth: null,
  screenStatus: {},
  sheetOpen: false,
  terminals: [],
  width: null,
};

const NO_STATUS: ScreenStatus = { badge: null, subtitle: null };

/** Tabs whose body wants the whole page: Full screen is offered, and leaving them leaves it. */
export function canFill(tab: Tab, registry: ScreenRegistry): boolean {
  return isScreenTab(tab) ? (registry.byKey.get(tab)?.fill ?? false) : fillsCore(tab);
}

/** The core tabs whose body wants the whole page: Files, Artifacts and a session's prompt. */
function fillsCore(tab: Tab): boolean {
  return tab === "files" || tab === "artifacts" || isPromptTab(tab);
}

/** The strip's tabs: Dashboard, Files, the resident plugin screens, the launcher screens opened, the items, the terminals, Artifacts, Notifications, Questions, Blockers. */
export function tabsOf(state: DockState, registry: ScreenRegistry): readonly Tab[] {
  return [
    "dashboard",
    ...(state.files === null ? [] : (["files"] as const)),
    ...registry.resident.map((screen) => screen.key),
    ...state.screens.open.filter((key) => registry.byKey.get(key)?.placement === "launcher"),
    ...state.items.map((item) => item.key),
    ...state.terminals.map((terminal) => terminal.key),
    ...state.browsers.map((browser) => browser.key),
    ...state.prompts.map(promptTabOf),
    ...(state.artifact === null ? [] : (["artifacts"] as const)),
    ...(state.notifications ? (["notifications"] as const) : []),
    ...READER_TABS.filter((tab) => state.readers[tab] !== undefined),
  ];
}

/** The open reader tab that is the active one; null when the active tab is no open reader tab. */
export function activeReaderOf(state: Pick<DockState, "active" | "readers">): ReaderTab | null {
  return isReaderTab(state.active) && state.readers[state.active] !== undefined
    ? state.active
    : null;
}

/** The width the active tab asks for, before the frame holds it (`drawnWidth`): the shared reading width on a reader tab. */
export function wantedWidthOf(state: DockState): number {
  return activeReaderOf(state) === null
    ? (state.width ?? DEFAULT_WIDTH_PX)
    : (state.readingWidth ?? READING_WIDTH_PX);
}

/**
 * Opening a reader tab folds the app sidebar to its icon rail first when that alone keeps the dock a column: a desk
 * frame (not a phone) under `DOCK_FITS_PX` that the fold's `gain` px (the rail's width less the icon rail's) bring to it.
 */
export function foldsSidebarToFit(phone: boolean, frame: number | null, gain: number): boolean {
  return !phone && frame !== null && frame < DOCK_FITS_PX && frame + gain >= DOCK_FITS_PX;
}

/** Closing reader tab `tab` gives the app sidebar back: it is the last reader tab open and opening one folded the sidebar. */
export function unfoldsSidebarOnClose(
  state: Pick<DockState, "readerReturn" | "readers">,
  tab: ReaderTab,
): boolean {
  return (
    state.readers[tab] !== undefined &&
    (state.readerReturn?.sidebarFolded ?? false) &&
    READER_TABS.every((other) => other === tab || state.readers[other] === undefined)
  );
}

function openReader(
  state: DockState,
  action: Extract<DockAction, { readonly type: "open-reader" }>,
): DockState {
  const was = state.readers[action.tab] ?? LIST_PLACE;
  const place: ReaderPlace =
    action.item === null ? { ...was, view: "list" } : { ...was, item: action.item, view: "reader" };
  const kept = state.readerReturn;
  const readerReturn: ReaderReturn =
    activeReaderOf(state) !== null && kept !== null
      ? { ...kept, sidebarFolded: kept.sidebarFolded || action.foldSidebar }
      : {
          active: state.active,
          folded: state.folded,
          full: state.full,
          sheetOpen: state.sheetOpen,
          sidebarFolded: action.foldSidebar || (kept?.sidebarFolded ?? false),
        };
  return reveal(
    { ...state, readerReturn, readers: { ...state.readers, [action.tab]: place } },
    action.tab,
    action.foldSidebar ? "column" : action.mode,
  );
}

function closeReader(state: DockState, tab: ReaderTab): DockState {
  if (state.readers[tab] === undefined) {
    return state;
  }
  const readers = { ...state.readers };
  delete readers[tab];
  const back = state.readerReturn;
  const anyLeft = READER_TABS.some((other) => readers[other] !== undefined);
  const next: DockState = { ...state, readerReturn: anyLeft ? back : null, readers };
  if (state.active !== tab) {
    return next;
  }
  return back === null
    ? { ...next, active: "dashboard" }
    : {
        ...next,
        active: back.active,
        folded: back.folded,
        full: back.full,
        sheetOpen: back.sheetOpen,
      };
}

function setReaderPlace(state: DockState, tab: ReaderTab, patch: Partial<ReaderPlace>): DockState {
  const place = state.readers[tab];
  if (place === undefined) {
    return state;
  }
  const keys = Object.keys(patch) as (keyof ReaderPlace)[];
  // A scroll reported again at the same offset leaves the state itself, so nothing draws again.
  if (keys.every((key) => patch[key] === place[key])) {
    return state;
  }
  return { ...state, readers: { ...state.readers, [tab]: { ...place, ...patch } } };
}

/** The tab that shows: the active one, else the Dashboard when its tab is not in the strip. */
export function activeOf(state: DockState, tabs: readonly Tab[]): Tab {
  return tabs.includes(state.active) ? state.active : "dashboard";
}

/** The file the Files tab shows; null with no history. */
export function currentFile(files: FileHistory | null): OpenParam | null {
  return files === null ? null : (files.entries[files.cursor] ?? null);
}

function sameOpen(a: OpenParam | null, b: OpenParam | null): boolean {
  return a !== null && b !== null && a.file === b.file && a.line === b.line;
}

/** `open` becomes the shown file: a new entry after the cursor (what was ahead of it is dropped), unless it already is. */
function pushFile(files: FileHistory | null, open: OpenParam): FileHistory {
  if (files === null) {
    return { cursor: 0, entries: [open] };
  }
  if (sameOpen(currentFile(files), open)) {
    return files;
  }
  const entries = [...files.entries.slice(0, files.cursor + 1), open].slice(-FILE_HISTORY_LIMIT);
  return { cursor: entries.length - 1, entries };
}

/** A file the URL names: the entry before or after the cursor moves the cursor (browser Back and Forward), else it is new. */
function takeFile(files: FileHistory | null, open: OpenParam): FileHistory {
  if (files === null || sameOpen(currentFile(files), open)) {
    return files ?? pushFile(null, open);
  }
  if (sameOpen(files.entries[files.cursor - 1] ?? null, open)) {
    return { ...files, cursor: files.cursor - 1 };
  }
  if (sameOpen(files.entries[files.cursor + 1] ?? null, open)) {
    return { ...files, cursor: files.cursor + 1 };
  }
  return pushFile(files, open);
}

/** `state` with `tab` shown and the dock made visible in `mode`: unfolded as a column, opened as a sheet. */
function reveal(state: DockState, tab: Tab, mode: DockMode, fill = fillsCore(tab)): DockState {
  return {
    ...state,
    active: tab,
    folded: mode === "column" ? false : state.folded,
    full: state.full && fill,
    sheetOpen: mode === "sheet" ? true : state.sheetOpen,
  };
}

export function dockReducer(state: DockState, action: DockAction): DockState {
  switch (action.type) {
    case "open-file":
      return reveal({ ...state, files: pushFile(state.files, action.open) }, "files", action.mode);
    case "file-back":
      return state.files === null || state.files.cursor === 0
        ? state
        : { ...state, files: { ...state.files, cursor: state.files.cursor - 1 } };
    case "file-forward":
      return state.files === null || state.files.cursor >= state.files.entries.length - 1
        ? state
        : { ...state, files: { ...state.files, cursor: state.files.cursor + 1 } };
    case "close-files":
      return {
        ...state,
        active: state.active === "files" ? "dashboard" : state.active,
        files: null,
        full: state.active === "files" ? false : state.full,
      };
    case "open-artifact":
      return reveal({ ...state, artifact: action.id }, "artifacts", action.mode);
    case "close-artifacts":
      return {
        ...state,
        active: state.active === "artifacts" ? "dashboard" : state.active,
        artifact: null,
        full: state.active === "artifacts" ? false : state.full,
      };
    case "open-notifications":
      return reveal({ ...state, notifications: true }, "notifications", action.mode);
    case "close-notifications":
      return {
        ...state,
        active: state.active === "notifications" ? "dashboard" : state.active,
        notifications: false,
      };
    case "url": {
      let next = state;
      if (action.file !== null && !sameOpen(currentFile(state.files), action.file)) {
        next = reveal({ ...next, files: takeFile(next.files, action.file) }, "files", action.mode);
      }
      if (action.artifact !== null && action.artifact !== state.artifact) {
        next = reveal({ ...next, artifact: action.artifact }, "artifacts", action.mode);
      }
      return next;
    }
    case "activate":
      return { ...state, active: action.tab, full: state.full && action.fill };
    case "open-item": {
      const items = state.items.some((item) => item.key === action.item.key)
        ? state.items.map((item) => (item.key === action.item.key ? action.item : item))
        : [...state.items, action.item];
      return reveal({ ...state, items }, action.item.key, action.mode);
    }
    case "sync-item":
      return {
        ...state,
        items: state.items.map((item) => (item.key === action.item.key ? action.item : item)),
      };
    case "replace-item": {
      const { item, key } = action;
      if (!state.items.some((open) => open.key === key)) {
        return state;
      }
      const items: DockItem[] = [];
      for (const open of state.items) {
        if (open.key === key) {
          items.push(item);
        } else if (open.key !== item.key) {
          items.push(open);
        }
      }
      return {
        ...state,
        active: state.active === key ? item.key : state.active,
        items,
        readerReturn:
          state.readerReturn?.active === key
            ? { ...state.readerReturn, active: item.key }
            : state.readerReturn,
      };
    }
    case "close-item":
      return {
        ...state,
        active: state.active === action.key ? "dashboard" : state.active,
        items: state.items.filter((item) => item.key !== action.key),
      };
    case "drop-items":
      return {
        ...state,
        active: itemOf(state, state.active)?.kind === action.kind ? "dashboard" : state.active,
        items: state.items.filter((item) => item.kind !== action.kind),
      };
    case "open-terminal": {
      const terminals = state.terminals.some((t) => t.key === action.terminal.key)
        ? state.terminals
        : [...state.terminals, action.terminal];
      return reveal({ ...state, terminals }, action.terminal.key, action.mode);
    }
    case "close-terminal":
      return {
        ...state,
        active: state.active === action.key ? "dashboard" : state.active,
        terminals: state.terminals.filter((t) => t.key !== action.key),
      };
    case "open-browser": {
      const browsers = state.browsers.some((b) => b.key === action.browser.key)
        ? state.browsers.map((b) => (b.key === action.browser.key ? action.browser : b))
        : [...state.browsers, action.browser];
      return reveal({ ...state, browsers }, action.browser.key, action.mode);
    }
    case "sync-browser": {
      const open = browserOf(state, action.browser.key);
      return open === null || open.title === action.browser.title
        ? state
        : {
            ...state,
            browsers: state.browsers.map((b) =>
              b.key === action.browser.key ? action.browser : b,
            ),
          };
    }
    case "close-browser":
      return {
        ...state,
        active: state.active === action.key ? "dashboard" : state.active,
        browsers: state.browsers.filter((b) => b.key !== action.key),
      };
    case "open-prompt": {
      const prompts = state.prompts.includes(action.session)
        ? state.prompts
        : [...state.prompts, action.session];
      return reveal({ ...state, prompts }, promptTabOf(action.session), action.mode);
    }
    case "close-prompt":
      return {
        ...state,
        active: state.active === action.key ? "dashboard" : state.active,
        full: state.active === action.key ? false : state.full,
        prompts: state.prompts.filter((session) => promptTabOf(session) !== action.key),
      };
    case "open-screen": {
      const open = state.screens.open.includes(action.key)
        ? state.screens.open
        : [...state.screens.open, action.key];
      return reveal(
        { ...state, screens: { ...state.screens, open } },
        action.key,
        action.mode,
        action.fill,
      );
    }
    case "close-screen":
      return {
        ...state,
        active: state.active === action.key ? "dashboard" : state.active,
        full: state.active === action.key ? false : state.full,
        screens: { ...state.screens, open: state.screens.open.filter((key) => key !== action.key) },
      };
    case "set-screen-badge": {
      const status = state.screenStatus[action.key] ?? NO_STATUS;
      return {
        ...state,
        screenStatus: { ...state.screenStatus, [action.key]: { ...status, badge: action.badge } },
      };
    }
    case "set-screen-subtitle": {
      const status = state.screenStatus[action.key] ?? NO_STATUS;
      return {
        ...state,
        screenStatus: { ...state.screenStatus, [action.key]: { ...status, subtitle: action.text } },
      };
    }
    case "prune-screens": {
      const live = new Set<string>(action.live);
      const gone = (key: string) => !live.has(key);
      // Nothing to drop leaves the state itself: the dock prunes on every registry change, and a new state would make one.
      if (
        !state.screens.open.some(gone) &&
        !state.screens.order.some(gone) &&
        !Object.keys(state.screenStatus).some(gone) &&
        !(isScreenTab(state.active) && gone(state.active))
      ) {
        return state;
      }
      const kept = (keys: readonly ScreenTab[]) => keys.filter((key) => live.has(key));
      return {
        ...state,
        active: isScreenTab(state.active) && !live.has(state.active) ? "dashboard" : state.active,
        screenStatus: Object.fromEntries(
          Object.entries(state.screenStatus).filter(([key]) => live.has(key)),
        ),
        screens: { open: kept(state.screens.open), order: kept(state.screens.order) },
      };
    }
    case "set-folded":
      return { ...state, folded: action.folded, full: action.folded ? false : state.full };
    case "set-sheet":
      return { ...state, full: action.open ? state.full : false, sheetOpen: action.open };
    case "set-width":
      return activeReaderOf(state) === null
        ? { ...state, width: Math.round(action.width) }
        : { ...state, readingWidth: Math.round(action.width) };
    case "open-reader":
      return openReader(state, action);
    case "close-reader":
      return closeReader(state, action.tab);
    case "set-reader-place":
      return setReaderPlace(state, action.tab, action.patch);
    case "set-full":
      return { ...state, full: action.full && action.fill };
    case "fit":
      // Widening the frame closes the sheet, and a sheet never has Full screen; narrowing opens nothing.
      return action.mode === "column" ? { ...state, sheetOpen: false } : { ...state, full: false };
  }
}

/**
 * The column's width as drawn in a frame `frame` wide: the wanted one (`wantedWidthOf`; null, the Dashboard's default)
 * held between the minimum and what leaves the page its own.
 */
export function drawnWidth(width: number | null, frame: number | null): number {
  const wanted = width ?? DEFAULT_WIDTH_PX;
  return frame === null
    ? wanted
    : Math.max(MIN_WIDTH_PX, Math.min(wanted, Math.max(MIN_WIDTH_PX, frame - PAGE_MIN_PX)));
}

/** How the dock shows in a frame `frame` wide (null until measured: a column). */
export function modeOf(phone: boolean, frame: number | null): DockMode {
  return phone || (frame !== null && frame < DOCK_FITS_PX) ? "sheet" : "column";
}

const openParam = z.object({
  file: z.string().min(1),
  line: z.number().int().positive().nullable(),
});
const NO_SCREENS = screenRegistry(undefined, []);

const stored = z.object({
  active: z.string(),
  artifact: z.string().min(1).nullable(),
  files: z
    .object({ cursor: z.number().int().min(0), entries: z.array(openParam).min(1) })
    .refine((h) => h.cursor < h.entries.length)
    .nullable(),
  folded: z.boolean(),
  screens: z
    .object({
      open: z.array(
        z.custom<ScreenTab>((value) => typeof value === "string" && isScreenTab(value)),
      ),
      order: z.array(
        z.custom<ScreenTab>((value) => typeof value === "string" && isScreenTab(value)),
      ),
    })
    .optional()
    .default({ open: [], order: [] }),
  prompts: z.array(z.string().min(1)).optional().default([]),
  terminals: z
    .array(z.object({ id: z.string().min(1), title: z.string() }))
    .optional()
    .default([]),
  v: z.union([z.literal(1), z.literal(2)]),
  width: z.number().positive().nullable(),
  readingWidth: z.number().positive().nullable().optional().default(null),
});

/** Where a workspace's dock is remembered in this browser. */
export function storageKey(project: string): string {
  return `overlord-dock:${project}`;
}

/**
 * The part of `state` that survives a reload. A reader tab is not: while one shows, the dock it took over (its tab and
 * fold) is what a reload comes back to.
 */
export function persistedOf(state: DockState): string {
  const back = activeReaderOf(state) === null ? null : state.readerReturn;
  return JSON.stringify({
    active: back?.active ?? state.active,
    artifact: state.artifact,
    files: state.files,
    folded: back?.folded ?? state.folded,
    prompts: state.prompts,
    screens: state.screens,
    terminals: state.terminals.map(({ id, title }) => ({ id, title })),
    readingWidth: state.readingWidth,
    v: 2,
    width: state.width,
  });
}

/** The state a reload restores from `raw`: the defaults for anything absent or unreadable. */
export function restore(raw: string | null): DockState {
  if (raw === null) {
    return INITIAL;
  }
  try {
    const read = stored.safeParse(JSON.parse(raw));
    if (!read.success) {
      return INITIAL;
    }
    const { active, artifact, files, folded, prompts, readingWidth, screens, terminals, width } =
      read.data;
    const restored = {
      ...INITIAL,
      artifact,
      files,
      folded,
      prompts: [...new Set(prompts)],
      screens,
      // Once per id, as `open-terminal` keeps them: storage another writer touched may repeat one.
      terminals: [...new Map(terminals.map((t) => [t.id, t])).values()].map(({ id, title }) => ({
        id,
        key: terminalTabOf(id),
        title,
      })),
      readingWidth,
      width,
    };
    const live = tabsOf(restored, NO_SCREENS);
    const tab = live.find((candidate) => candidate === active);
    return { ...restored, active: tab ?? (isScreenTab(active) ? active : "dashboard") };
  } catch {
    return INITIAL;
  }
}
