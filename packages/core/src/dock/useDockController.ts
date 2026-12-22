import type { PluginsView } from "@overlord/api/plugins/query";
import { closeTerminal } from "@overlord/api/terminal/terminal";
import {
  type RefObject,
  useCallback,
  useEffect,
  useEffectEvent,
  useMemo,
  useReducer,
  useRef,
  useState,
} from "react";
import type { Citation, CiteChannel } from "../chat/cite";
import { type OpenParam, openOf, searchOf } from "../files/search";
import { screenRegistry } from "../plugins/registry";
import type { StringStore } from "../stringStore";
import type { ReaderPlace, ReaderTab } from "./readers";
import {
  activeOf,
  activeReaderOf,
  type BrowserTab,
  browserTabOf,
  canFill,
  type DockItem,
  dockReducer,
  drawnWidth,
  foldsSidebarToFit,
  type ItemKind,
  type ItemTab,
  modeOf,
  type PromptTab,
  persistedOf,
  restore,
  type ScreenBadge,
  type ScreenTab,
  storageKey,
  type Tab,
  type TerminalTab,
  tabsOf,
  terminalOf,
  terminalTabOf,
  unfoldsSidebarOnClose,
  wantedWidthOf,
} from "./state";

/**
 * The app sidebar beside the dock's frame, as its view registers it: read at the moment a reader tab opens, so the
 * fold is decided on the frame as it is then.
 */
export type DockSidebar = {
  /** The sidebar is open at its full width (not the icon rail). */
  readonly isOpen: () => boolean;
  /** The px folding it to the icon rail gives the frame: its width less the icon rail's. */
  readonly foldGain: () => number;
  readonly setOpen: (open: boolean) => void;
};

/** A chat's cite function: `queueKey` makes a citation replace an unsent one queued under the same key. */
/** Who asked for the focus: the page head's dock button, the active tab in the strip, or the Files or Artifacts tab's content. */
export type FocusTarget = "toggle" | "tab" | "files" | "artifacts";

/** What the dock's URL half carries: the page's `file`, `line` and `artifact` search params. */
export type DockUrl = {
  readonly file: string | undefined;
  readonly line: number | undefined;
  readonly artifact: string | null;
};

/**
 * The dock's state and the calls that drive it: one `DockState` in a reducer (rules in `state.ts`), remembered per
 * workspace in `store`, the URL's file and artifact taken into it once the frame is measured, the items list pages open
 * as tabs, the chats' cite sinks and the focus requests. What is bound to the page (the frame element, the item
 * tabs' hosts, the keyboard) stays with the view; the URL it writes is `pushSearch`.
 */
export function useDockController({
  enabled,
  project,
  phone,
  frameWidth,
  store,
  url,
  view,
  pushSearch,
  sidebar,
}: {
  readonly enabled: boolean;
  readonly project: string;
  readonly phone: boolean;
  /** The frame the dock is measured against, px; null until measured. */
  readonly frameWidth: number | null;
  readonly store: StringStore;
  readonly url: DockUrl;
  /** The plugins overlordd loaded; undefined until read, when no screen is listed and none is dropped. */
  readonly view: PluginsView | undefined;
  /** Writes `patch` into the page's search params, replacing the history entry or pushing one. */
  readonly pushSearch: (patch: Record<string, unknown>, replace: boolean) => void;
  /** The app sidebar a reader tab may fold to its icon rail; null inside while none is mounted. */
  readonly sidebar: RefObject<DockSidebar | null>;
}) {
  const [state, dispatch] = useReducer(dockReducer, project, (key) =>
    restore(store.read(storageKey(key))),
  );
  const mode = modeOf(phone, frameWidth);
  const [citeChannels, setCiteChannels] = useState<ReadonlyMap<string, CiteChannel>>(new Map());
  const [focus, setFocus] = useState<{
    readonly target: FocusTarget;
    readonly request: number;
  } | null>(null);
  const focusAnswered = useRef<number | null>(null);
  const requestFocus = useCallback(
    (target: FocusTarget) => setFocus((was) => ({ request: (was?.request ?? 0) + 1, target })),
    [],
  );

  const persisted = persistedOf(state);
  useEffect(() => {
    store.write(storageKey(project), persisted);
  }, [store, project, persisted]);

  useEffect(() => dispatch({ mode, type: "fit" }), [mode]);

  const takeUrl = useEffectEvent((file: OpenParam | null, artifact: string | null) =>
    dispatch({ artifact, file, mode, type: "url" }),
  );
  // Taken in once the frame is measured: before, the column-or-sheet choice is unknown, and a deep link on a narrow
  // window would unfold a column that never shows instead of opening the sheet.
  const measured = frameWidth !== null;
  useEffect(() => {
    if (measured) {
      takeUrl(openOf({ file: url.file, line: url.line }), url.artifact);
    }
  }, [measured, url.file, url.line, url.artifact]);
  const [itemOpensWaiting, setItemOpensWaiting] = useState<readonly DockItem[]>([]);
  useEffect(() => {
    if (measured && itemOpensWaiting.length > 0) {
      setItemOpensWaiting([]);
      for (const item of itemOpensWaiting) {
        dispatch({ item, mode, type: "open-item" });
      }
    }
  }, [measured, itemOpensWaiting, mode]);

  // Stable, so a page's effect that registers its items does not run again when the dock's state changes.
  const dropItems = useCallback((kind: ItemKind) => dispatch({ kind, type: "drop-items" }), []);
  const syncItem = useCallback((item: DockItem) => dispatch({ item, type: "sync-item" }), []);
  const replaceItem = useCallback(
    (key: ItemTab, item: DockItem) => dispatch({ item, key, type: "replace-item" }),
    [],
  );
  const closeItem = useCallback((key: ItemTab) => dispatch({ key, type: "close-item" }), []);
  const registerCiteChannel = useCallback((session: string, channel: CiteChannel) => {
    setCiteChannels((was) => new Map(was).set(session, channel));
    return () =>
      setCiteChannels((was) => {
        const next = new Map(was);
        next.delete(session);
        return next;
      });
  }, []);

  // Citations made while `session`'s chat is not on screen; the chat takes them into its composer when it mounts.
  const queuedCites = useRef(
    new Map<string, { citation: Citation; queueKey: string | undefined }[]>(),
  );
  const queueCite = useCallback((session: string, citation: Citation, queueKey?: string) => {
    const waiting = queuedCites.current.get(session) ?? [];
    waiting.push({ citation, queueKey });
    queuedCites.current.set(session, waiting);
  }, []);
  const takeQueuedCites = useCallback((session: string) => {
    const waiting = queuedCites.current.get(session) ?? [];
    queuedCites.current.delete(session);
    return waiting;
  }, []);

  const registry = useMemo(
    () => screenRegistry(view, state.screens.order),
    [view, state.screens.order],
  );
  // A screen tab whose plugin is gone is dropped, but only once the plugins were read.
  useEffect(() => {
    if (view !== undefined) {
      dispatch({ live: [...registry.byKey.keys()], type: "prune-screens" });
    }
  }, [view, registry]);
  const tabs = tabsOf(state, registry);
  const active = activeOf(state, tabs);
  const visible = enabled && (mode === "column" ? !state.folded : state.sheetOpen);

  const openFile = useCallback(
    (open: OpenParam) => {
      dispatch({ mode, open, type: "open-file" });
      requestFocus("files");
      pushSearch(searchOf(open), false);
    },
    [mode, pushSearch, requestFocus],
  );
  const step = useCallback(
    (type: "file-back" | "file-forward") => {
      const files = state.files;
      const to = files?.entries[files.cursor + (type === "file-back" ? -1 : 1)];
      if (to !== undefined) {
        dispatch({ type });
        pushSearch(searchOf(to), true);
      }
    },
    [pushSearch, state.files],
  );
  /** Folds the column or closes the sheet, the focus where it is. */
  const fold = useCallback(
    () =>
      dispatch(
        mode === "column"
          ? { folded: true, type: "set-folded" }
          : { open: false, type: "set-sheet" },
      ),
    [mode],
  );
  const hide = useCallback(() => {
    fold();
    requestFocus("toggle");
  }, [fold, requestFocus]);
  const show = useCallback(() => {
    dispatch(
      mode === "column" ? { folded: false, type: "set-folded" } : { open: true, type: "set-sheet" },
    );
    requestFocus("tab");
  }, [mode, requestFocus]);

  const openReader = useCallback(
    (tab: ReaderTab, item: string | null = null) => {
      const rail = sidebar.current;
      const foldSidebar =
        rail?.isOpen() === true && foldsSidebarToFit(phone, frameWidth, rail.foldGain());
      if (foldSidebar) {
        rail.setOpen(false);
      }
      dispatch({ foldSidebar, item, mode, tab, type: "open-reader" });
      // At an entry the reader moves the focus to its own heading; at the list the strip's tab takes it.
      if (item === null) {
        requestFocus("tab");
      }
    },
    [frameWidth, mode, phone, requestFocus, sidebar],
  );
  // Only what the reader calls read: their hook changes with the reader tabs, not with every move of the dock.
  const { active: activeTab, readerReturn, readers: places } = state;
  /** Closes `tab`; `refocus` (the focus was in the dock) moves it to the tab put back, or the dock button when hidden. */
  const closeReader = useCallback(
    (tab: ReaderTab, refocus = false) => {
      const unfold = unfoldsSidebarOnClose({ readerReturn, readers: places }, tab);
      const back = activeTab === tab ? readerReturn : null;
      dispatch({ tab, type: "close-reader" });
      if (unfold) {
        sidebar.current?.setOpen(true);
      }
      if (refocus) {
        const hidden = back !== null && (mode === "column" ? back.folded : !back.sheetOpen);
        requestFocus(hidden ? "toggle" : "tab");
      }
    },
    [activeTab, mode, places, readerReturn, requestFocus, sidebar],
  );
  const readers = useMemo(
    () => ({
      close: closeReader,
      open: openReader,
      placeOf: (tab: ReaderTab): ReaderPlace | null => places[tab] ?? null,
      setPlace: (tab: ReaderTab, patch: Partial<ReaderPlace>) =>
        dispatch({ patch, tab, type: "set-reader-place" }),
      /** Closes `tab` when it is the one showing, else opens it at its list. */
      toggle: (tab: ReaderTab, refocus = false) => {
        if (visible && activeReaderOf({ active: activeTab, readers: places }) === tab) {
          closeReader(tab, refocus);
        } else {
          openReader(tab);
        }
      },
    }),
    [activeTab, closeReader, openReader, places, visible],
  );

  return useMemo(
    () => ({
      activate: (tab: Tab) => dispatch({ fill: canFill(tab, registry), tab, type: "activate" }),
      active,
      citeChannels,
      closeArtifacts: () => {
        dispatch({ type: "close-artifacts" });
        pushSearch({ artifact: undefined }, true);
      },
      closeNotifications: () => dispatch({ type: "close-notifications" }),
      closeFiles: () => {
        dispatch({ type: "close-files" });
        pushSearch(searchOf(null), true);
      },
      fileBack: () => step("file-back"),
      fileForward: () => step("file-forward"),
      focus,
      focusAnswered,
      fold,
      hide,
      mode,
      openArtifact: (id: string) => {
        dispatch({ id, mode, type: "open-artifact" });
        pushSearch({ artifact: id }, false);
        requestFocus("artifacts");
      },
      readers,
      showArtifact: (id: string) => {
        dispatch({ id, mode, type: "open-artifact" });
        pushSearch({ artifact: id }, false);
      },
      openFile,
      queueCite,
      openNotifications: () => {
        dispatch({ mode, type: "open-notifications" });
        requestFocus("tab");
      },
      registerCiteChannel,
      registry,
      screens: {
        close: (key: ScreenTab) => dispatch({ key, type: "close-screen" }),
        open: (key: ScreenTab) => {
          dispatch({ fill: canFill(key, registry), key, mode, type: "open-screen" });
          requestFocus("tab");
        },
        setBadge: (key: ScreenTab, badge: ScreenBadge | null) =>
          dispatch({ badge, key, type: "set-screen-badge" }),
        setSubtitle: (key: ScreenTab, text: string | null) =>
          dispatch({ key, text, type: "set-screen-subtitle" }),
      },
      setFull: (on: boolean) =>
        dispatch({ fill: canFill(state.active, registry), full: on, type: "set-full" }),
      setSheetOpen: (open: boolean) => dispatch({ open, type: "set-sheet" }),
      setWidth: (px: number) => dispatch({ type: "set-width", width: px }),
      show,
      state,
      tabs,
      takeQueuedCites,
      items: {
        close: closeItem,
        drop: dropItems,
        open: (item: DockItem) =>
          measured
            ? dispatch({ item, mode, type: "open-item" })
            : setItemOpensWaiting((w) => [...w, item]),
        replace: replaceItem,
        sync: syncItem,
      },
      browsers: {
        close: (key: BrowserTab) => dispatch({ key, type: "close-browser" }),
        /** Refreshes an open tab's title as the live view learns it. */
        sync: (id: string, title: string) =>
          dispatch({ browser: { id, key: browserTabOf(id), title }, type: "sync-browser" }),
        /** Shows server-browser tab `id` in a dock tab of its own, or focuses it when open. */
        open: (id: string, title: string) => {
          dispatch({
            browser: { id, key: browserTabOf(id), title },
            mode,
            type: "open-browser",
          });
          requestFocus("tab");
        },
      },
      prompts: {
        close: (key: PromptTab) => dispatch({ key, type: "close-prompt" }),
        /** Opens `session`'s system prompt in a tab of its own and shows it. */
        open: (session: string) => {
          dispatch({ mode, session, type: "open-prompt" });
          requestFocus("tab");
        },
      },
      terminals: {
        /**
         * Closes terminal `key`'s tab and ends its shell; rejects with overlordd's refusal (the shell then lives on
         * until its two minutes without a tab end it), which the caller says.
         */
        close: async (key: TerminalTab) => {
          const terminal = terminalOf(state, key);
          dispatch({ key, type: "close-terminal" });
          if (terminal !== null) {
            await closeTerminal(terminal.id);
          }
        },
        /** Shows a terminal the API just opened in a tab of its own. */
        open: (id: string, title: string) => {
          dispatch({
            mode,
            terminal: { id, key: terminalTabOf(id), title },
            type: "open-terminal",
          });
          requestFocus("tab");
        },
      },
      visible,
      width: drawnWidth(wantedWidthOf(state), frameWidth),
    }),
    [
      active,
      citeChannels,
      closeItem,
      dropItems,
      focus,
      fold,
      frameWidth,
      hide,
      measured,
      mode,
      openFile,
      pushSearch,
      queueCite,
      readers,
      registerCiteChannel,
      registry,
      replaceItem,
      requestFocus,
      show,
      state,
      step,
      syncItem,
      tabs,
      takeQueuedCites,
      visible,
    ],
  );
}

export type DockController = ReturnType<typeof useDockController>;
