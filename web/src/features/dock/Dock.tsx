import { isReaderTab } from "@overlord/core/dock/readers";
import {
  browserIdOf,
  drawnWidth,
  type ItemTab,
  isBrowserTab,
  isPromptTab,
  isScreenTab,
  isTerminalTab,
  itemOf,
  MIN_WIDTH_PX,
  PAGE_MIN_PX,
  promptSessionOf,
  type Tab,
  terminalIdOf,
} from "@overlord/core/dock/state";
import {
  cubic,
  MOTION_DURATION_MS,
  MOTION_EASE,
  MOTION_EASE_MOVE,
  MOTION_FAST_MS,
  MOTION_NUDGE_PX,
  shiftX,
} from "@overlord/core/tokens/motion";
import { cn } from "cn";
import { AnimatePresence } from "motion/react";
import {
  type ComponentType,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Sheet, SheetContent, SheetTitle } from "@/components/molecules/Sheet";
import { useSidebarOrNull } from "@/components/organisms/Sidebar";
import { BlockersTab } from "@/features/blockers/BlockersTab";
import { BrowserLiveView } from "@/features/browser/BrowserLiveView";
import { Dashboard } from "@/features/dashboard/Dashboard";
import { WorkSlot } from "@/features/notify/WorkSlot";
import { PluginFrame } from "@/features/plugins/PluginFrame";
import { SessionPromptTab } from "@/features/prompts/SessionPromptTab";
import { QuestionsTab } from "@/features/questions/QuestionsTab";
import { HeldAnswerActions } from "@/features/readers/HeldAnswerActions";
import { useHeldIds } from "@/features/readers/heldAnswers";
import { TerminalView } from "@/features/terminal/TerminalView";
import { useReducedMotion } from "@/lib/motion";
import { useDock } from "./DockProvider";
import { DockSlot } from "./DockSlot";
import { DockTabs, panelId, tabId } from "./DockTabs";
import { ArtifactsTab } from "./tabs/ArtifactsTab";
import { type BuiltinTab, isBuiltinTab } from "./tabs/builtin";
import { FilesTab } from "./tabs/FilesTab";
import { NotificationsTab } from "./tabs/NotificationsTab";

/** An arrow key's step on the resize handle, in pixels. */
const STEP_PX = 16;

/**
 * The dock's left edge as a `separator`: dragged, or arrowed while focused, it sets the one width the whole dock keeps.
 * The width is held between the dock's minimum and what leaves the page its own (`drawnWidth`).
 */
function ResizeHandle({
  width,
  onDrag,
}: {
  /** The width drawn now: the drag's while one runs, else the dock's. */
  readonly width: number;
  /** The width a drag in progress draws, committed to the dock (and its storage) only when the pointer lets go. */
  readonly onDrag: (px: number | null) => void;
}) {
  const dock = useDock();
  const frame = dock.frameWidth;
  const percentOf = (px: number) => Math.round((px / (frame ?? window.innerWidth)) * 100);
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const right = dock.frame?.getBoundingClientRect().right;
    if (right !== undefined && event.currentTarget.hasPointerCapture(event.pointerId)) {
      onDrag(drawnWidth(right - event.clientX, frame));
    }
  };
  const onPointerUp = () => {
    dock.setWidth(width);
    onDrag(null);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const wanted: Record<string, number> = {
      ArrowLeft: width + STEP_PX,
      ArrowRight: width - STEP_PX,
      End: frame === null ? width : frame - PAGE_MIN_PX,
      Home: MIN_WIDTH_PX,
    };
    const to = wanted[event.key];
    if (to !== undefined) {
      event.preventDefault();
      dock.setWidth(drawnWidth(to, frame));
    }
  };
  return (
    // biome-ignore lint/a11y/useSemanticElements: a draggable split has no element of its own; `separator` is its ARIA role.
    <div
      aria-label="Resize the side panel"
      aria-orientation="vertical"
      aria-valuemax={percentOf(Math.max(MIN_WIDTH_PX, (frame ?? window.innerWidth) - PAGE_MIN_PX))}
      aria-valuemin={percentOf(MIN_WIDTH_PX)}
      aria-valuenow={percentOf(width)}
      aria-valuetext={`${Math.round(width)} pixels`}
      className="group absolute inset-y-0 -left-1 z-float flex w-2 cursor-col-resize touch-none items-center justify-center outline-none focus-visible:bg-ring"
      data-testid="dock-handle"
      onKeyDown={onKeyDown}
      onPointerDown={(event) => event.currentTarget.setPointerCapture(event.pointerId)}
      onLostPointerCapture={onPointerUp}
      onPointerMove={onPointerMove}
      role="separator"
      tabIndex={0}
    >
      <span className="h-8 w-0.5 rounded-full bg-border-strong group-hover:bg-ring" />
    </div>
  );
}

/** A CSS length in rem (`2rem`), in px at the root's font size. */
function remToPx(length: string): number {
  return (
    Number.parseFloat(length) *
    Number.parseFloat(getComputedStyle(document.documentElement).fontSize)
  );
}

/**
 * Lets the dock fold the app sidebar to its icon rail when a reader tab opens on a narrow desk, and unfold it when the
 * tab closes. Renders nothing; lives inside the sidebar's provider and the dock's.
 */
function DockSidebarLink() {
  const { registerSidebar } = useDock();
  const sidebar = useSidebarOrNull();
  const live = useRef(sidebar);
  live.current = sidebar;
  const present = sidebar !== null;
  useEffect(
    () =>
      !present
        ? undefined
        : registerSidebar({
            foldGain: () => {
              const gap = document.querySelector<HTMLElement>("[data-slot=sidebar-gap]");
              const style = getComputedStyle(gap ?? document.documentElement);
              const rail =
                remToPx(style.getPropertyValue("--rail-item-h")) +
                2 * remToPx(style.getPropertyValue("--rail-inset"));
              return Math.max(0, (gap?.offsetWidth ?? 0) - rail);
            },
            isOpen: () => (live.current?.open ?? false) && !live.current?.isMobile,
            // A growing frame would keep resizing the dock after its controls are visible.
            setOpen: (next) => live.current?.setOpen(next, "instant"),
          }),
    [present, registerSidebar],
  );
  return null;
}

/** An item tab's body is only the place its list page draws the item's panel into (`ItemSlot`). */
function ItemHost({ tab }: { readonly tab: ItemTab }) {
  const { setHost } = useDock().items;
  const ref = useCallback((el: HTMLDivElement | null) => setHost(tab, el), [setHost, tab]);
  return <div className="flex min-h-0 flex-1 flex-col" ref={ref} />;
}

/** The body of each built-in tab (its strip entry is `BUILTIN_TABS`): a new built-in tab fails to compile until it has one. */
const BODIES: Readonly<Record<BuiltinTab, ComponentType>> = {
  artifacts: ArtifactsTab,
  blockers: BlockersTab,
  dashboard: Dashboard,
  files: FilesTab,
  notifications: NotificationsTab,
  questions: QuestionsTab,
};

function BodyOf({ tab }: { readonly tab: Tab }) {
  const { registry } = useDock();
  if (isBuiltinTab(tab)) {
    const Body = BODIES[tab];
    return <Body />;
  }
  if (isScreenTab(tab)) {
    const screen = registry.byKey.get(tab);
    return screen === undefined ? null : <PluginFrame screen={screen} />;
  }
  if (isTerminalTab(tab)) {
    return <TerminalView id={terminalIdOf(tab)} />;
  }
  if (isBrowserTab(tab)) {
    return <BrowserLiveView id={browserIdOf(tab)} />;
  }
  return isPromptTab(tab) ? (
    <SessionPromptTab session={promptSessionOf(tab)} />
  ) : (
    <ItemHost tab={tab} />
  );
}

/**
 * Fades the dock's bodies through as the shown tab changes: the one going stays drawn over the same place, out of the
 * flow and inert, and fades out away from the tab picked (`--motion-fast`); then the one coming fades in.
 * Other tabs nudge in from the side; reader tabs fade at rest so a press starts and ends on the same target.
 * Returns the tab going while it fades, else null. A tab
 * that closed goes at once; a reader who asked for less motion gets the fades alone. Bodies are never unmounted: a
 * hidden tab keeps its scroll, its file and its frame.
 */
function useTabSwitch(
  tabs: readonly Tab[],
  active: Tab,
  panels: RefObject<Map<Tab, HTMLDivElement>>,
): Tab | null {
  const still = useReducedMotion();
  const [shown, setShown] = useState({ active, leaving: null as Tab | null });
  if (shown.active !== active) {
    setShown({ active, leaving: tabs.includes(shown.active) ? shown.active : null });
  }
  const { leaving } = shown;
  const from = useRef(active);
  // biome-ignore lint/correctness/useExhaustiveDependencies: once per switch; the tab going is read as of that switch.
  useLayoutEffect(() => {
    const was = from.current;
    from.current = active;
    const into = panels.current.get(active);
    if (was === active || into === undefined || typeof into.animate !== "function") {
      setShown((now) => (now.leaving === null ? now : { ...now, leaving: null }));
      return;
    }
    const nudge =
      (still ? 0 : MOTION_NUDGE_PX) * (tabs.indexOf(active) < tabs.indexOf(was) ? -1 : 1);
    into.animate(
      [
        { opacity: 0, transform: isReaderTab(active) ? "none" : shiftX(nudge) },
        { opacity: 1, transform: "none" },
      ],
      {
        // Starts as the one going has faded; held at its first frame until then.
        delay: leaving === null ? 0 : MOTION_FAST_MS,
        duration: MOTION_DURATION_MS,
        easing: cubic(MOTION_EASE),
        fill: "backwards",
      },
    );
    const out = leaving === null ? undefined : panels.current.get(leaving);
    const fade = out?.animate(
      [
        { opacity: 1, transform: "none" },
        { opacity: 0, transform: shiftX(-nudge) },
      ],
      { duration: MOTION_FAST_MS, easing: cubic(MOTION_EASE_MOVE), fill: "forwards" },
    );
    const gone = () =>
      setShown((now) => (now.leaving === leaving ? { ...now, leaving: null } : now));
    if (fade === undefined) {
      gone();
      return;
    }
    fade.finished.then(gone, () => undefined);
    return () => fade.cancel();
  }, [active]);
  return leaving;
}

/** The strip and one body per open tab, all mounted: a hidden tab keeps its scroll, its file and its frame. */
function DockContent({ edge }: { readonly edge: "fold" | "close" }) {
  const dock = useDock();
  const panels = useRef(new Map<Tab, HTMLDivElement>());
  const leaving = useTabSwitch(dock.tabs, dock.active, panels);
  return (
    <>
      <DockTabs edge={edge} />
      {/* `isolate`: the body coming is drawn over the one going, and neither over the dock's resize handle. */}
      <div className="relative isolate flex min-h-0 flex-1 flex-col">
        {dock.tabs.map((tab) => (
          <div
            aria-hidden={tab === leaving ? true : undefined}
            aria-labelledby={tabId(tab)}
            className={cn(
              "flex min-h-0 flex-1 flex-col",
              tab === "dashboard" ? "bg-sidebar" : "bg-card",
              tab === dock.active
                ? "relative z-10"
                : tab === leaving
                  ? "pointer-events-none absolute inset-0"
                  : "hidden",
            )}
            id={panelId(tab)}
            inert={tab === leaving}
            key={tab}
            ref={(el) => {
              if (el === null) {
                panels.current.delete(tab);
              } else {
                panels.current.set(tab, el);
              }
            }}
            role="tabpanel"
          >
            <BodyOf tab={tab} />
          </div>
        ))}
      </div>
      <HeldAnswerActions place="dock" />
    </>
  );
}

/** The column: the dock beside the page, or, in Full screen, over the page's whole row. Stories draw it alone. */
export function DockColumn() {
  const dock = useDock();
  const full = dock.state.full;
  const [drag, setDrag] = useState<number | null>(null);
  const width = drag ?? dock.width;
  return (
    <aside
      aria-label="Side panel"
      className="relative flex h-full min-w-0 flex-1 flex-col border-l border-border bg-sidebar text-sidebar-foreground"
      data-dock=""
      data-testid="dock"
      // Escape anywhere in the dock leaves Full screen, the tab strip included.
      onKeyDown={(event) => {
        if (event.key === "Escape" && full && !event.defaultPrevented) {
          event.preventDefault();
          dock.setFull(false);
        }
      }}
      style={full ? undefined : { width }}
    >
      {full ? null : <ResizeHandle onDrag={setDrag} width={width} />}
      <DockContent edge="fold" />
      {full ? (
        <div className="shrink-0 px-3">
          <WorkSlot preferred />
        </div>
      ) : null}
    </aside>
  );
}

/** The sheet, for a frame narrower than `DOCK_FITS_PX` and for a phone: the same strip as its one head. */
function DockSheet() {
  const dock = useDock();
  const blockers = useHeldIds("blockers");
  const questions = useHeldIds("questions");
  const open = dock.state.sheetOpen;
  const readerWork =
    dock.active === "blockers" ||
    dock.active === "questions" ||
    blockers.size > 0 ||
    questions.size > 0;
  return (
    // Closed by Escape, Close or the backdrop, the focus goes to the page head's dock button (`hide`), not the dialog's
    // own guess: the element focused before it opened may be gone. Over an item's panel it goes back to the item's row
    // instead, which its page does (`usePanelFocus`): the row opened the sheet, so closing it returns there.
    <Sheet
      onOpenChange={(open) => {
        if (open) {
          dock.setSheetOpen(true);
        } else if (itemOf(dock.state, dock.active) === null) {
          dock.hide();
        } else {
          dock.fold();
        }
      }}
      open={open}
    >
      <SheetContent
        className="gap-0 bg-sidebar data-[side=right]:max-md:w-full data-[side=right]:sm:max-w-lg"
        data-dock=""
        finalFocus={false}
        showCloseButton={false}
        side="right"
        slide={!isReaderTab(dock.active)}
      >
        <SheetTitle className="sr-only">Side panel</SheetTitle>
        <DockContent edge="close" />
        {/* A modal makes the composer and floating host outside it inaccessible. */}
        {open && readerWork ? (
          <div className="shrink-0 px-3">
            <WorkSlot preferred />
          </div>
        ) : null}
      </SheetContent>
    </Sheet>
  );
}

/**
 * What the shell puts under the sidebar's inset: the page (`children`, the page scroller) and the dock beside it, both
 * inside the one frame the dock is measured against. The column slides in over the page's edge and docks (the page
 * narrows once, at rest); Full screen hides the page without unmounting it, so the chat keeps its scroll, draft and live
 * stream. A sheet is drawn by its own portal.
 */
export function DockFrame({ children }: { readonly children: ReactNode }) {
  const dock = useDock();
  const column = dock.mode === "column";
  const full = column && dock.visible && dock.state.full;
  // The same two wrappers with or without a dock, so the page never remounts when its workspace turns up.
  return (
    <div
      className="relative flex min-h-0 min-w-0 flex-1 overflow-x-clip"
      ref={dock.enabled ? dock.setFrame : undefined}
    >
      <DockSidebarLink />
      <div className={cn("flex min-h-0 min-w-0 flex-1 flex-col", full && "hidden")}>{children}</div>
      {!dock.enabled ? null : column ? (
        <AnimatePresence initial={false}>
          {dock.visible ? (
            // `min-w-0`: in Full screen the slot takes the row's width, never its content's (a wide table or line would
            // widen it past the frame, which clips it).
            <DockSlot
              className={full ? "min-w-0 flex-1" : undefined}
              key="dock"
              stationary={isReaderTab(dock.active)}
            >
              <DockColumn />
            </DockSlot>
          ) : null}
        </AnimatePresence>
      ) : (
        <DockSheet />
      )}
    </div>
  );
}
