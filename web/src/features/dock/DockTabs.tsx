import { messageOf } from "@overlord/api/errors";
import {
  browserOf,
  isBrowserTab,
  isPromptTab,
  isScreenTab,
  isTerminalTab,
  itemOf,
  promptSessionOf,
  type ScreenBadge,
  type Tab,
  terminalOf,
} from "@overlord/core/dock/state";
import {
  LAYOUT_SPRING,
  MOTION_DURATION_S,
  MOTION_EASE,
  MOTION_FAST_S,
} from "@overlord/core/tokens/motion";
import { cn } from "cn";
import {
  CalendarClockIcon,
  GlobeIcon,
  ListTodoIcon,
  PanelRightCloseIcon,
  PlusIcon,
  ScrollTextIcon,
  SquareTerminalIcon,
  XIcon,
} from "lucide-react";
import { AnimatePresence, m, useIsPresent } from "motion/react";
import {
  type KeyboardEvent,
  type ReactNode,
  type Ref,
  type RefObject,
  useEffect,
  useRef,
} from "react";
import { Button } from "@/components/atoms/Button";
import { Count } from "@/components/atoms/Count";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { Tip } from "@/components/atoms/Tooltip";
import { HeaderIconButton } from "@/components/molecules/HeaderIconButton";
import { SheetClose } from "@/components/molecules/Sheet";
import { SourceMark } from "@/components/molecules/SourceMark";
import { HEADER_BAR, HEADER_INSET } from "@/components/organisms/PageHeader";
import { SCREEN_ICONS } from "@/features/plugins/screenIcons";
import { postFailure } from "@/lib/notify";
import { type DockApi, useDock, useFocusRequest } from "./DockProvider";
import { DOCK_SHORTCUT } from "./shortcut";
import { BUILTIN_TABS, isBuiltinTab } from "./tabs/builtin";

/**
 * A strip too narrow for its tabs scrolls: a tab that becomes the shown one (opened, picked, a row's link) comes into
 * view, and the strip stays at its start whenever the shown tab fits from there, so the first tab is never cut.
 */
function useRevealActiveTab(
  buttons: RefObject<Map<Tab, HTMLButtonElement>>,
  active: Tab,
  count: number,
) {
  // biome-ignore lint/correctness/useExhaustiveDependencies: a tab opened or closed changes what fits; the strip is read from the DOM.
  useEffect(() => {
    const tab = buttons.current.get(active)?.parentElement;
    const list = tab?.parentElement;
    if (tab != null && list != null) {
      const right = tab.offsetLeft + tab.offsetWidth;
      if (right <= list.clientWidth) {
        list.scrollLeft = 0;
      } else if (right > list.scrollLeft + list.clientWidth) {
        list.scrollLeft = right - list.clientWidth;
      } else if (tab.offsetLeft < list.scrollLeft) {
        list.scrollLeft = tab.offsetLeft;
      }
    }
  }, [active, count]);
}

export const tabId = (tab: Tab) => `dock-tab-${tab}`;
export const panelId = (tab: Tab) => `dock-panel-${tab}`;

const ICON = "size-4 shrink-0";

/** What the strip draws and does for one tab, decided once by its kind. */
type TabView = {
  readonly label: string | undefined;
  readonly icon: ReactNode;
  /** A title the user or a page chose (an item, a terminal, a browser tab, a prompt) is cut to the tab's width. */
  readonly truncate: boolean;
  /** The tab is an item's: its × drops on a phone. */
  readonly item: boolean;
  /** The Dashboard and the resident plugin screens stay; every other tab closes from the strip. */
  readonly closable: boolean;
  readonly close: () => void;
  readonly subtitle: string | null | undefined;
  readonly badge: ScreenBadge | null | undefined;
};

function tabView(dock: DockApi, tab: Tab): TabView {
  const plain = {
    badge: undefined,
    item: false,
    subtitle: undefined,
    truncate: false,
  };
  if (isBuiltinTab(tab)) {
    const builtin = BUILTIN_TABS[tab];
    return {
      ...plain,
      close: () => builtin.close?.(dock),
      closable: builtin.close !== null,
      icon: builtin.Icon == null ? null : <builtin.Icon aria-hidden="true" className={ICON} />,
      label: builtin.label,
    };
  }
  if (isTerminalTab(tab)) {
    const terminal = terminalOf(dock.state, tab);
    return {
      ...plain,
      close: () =>
        void dock.terminals
          .close(tab)
          .catch((error: unknown) =>
            postFailure("Couldn't end the terminal's shell", messageOf(error), { area: "Actions" }),
          ),
      closable: true,
      icon: terminal === null ? null : <SquareTerminalIcon aria-hidden="true" className={ICON} />,
      label: terminal?.title,
      truncate: terminal !== null,
    };
  }
  if (isBrowserTab(tab)) {
    const browser = browserOf(dock.state, tab);
    return {
      ...plain,
      close: () => dock.browsers.close(tab),
      closable: true,
      icon: <GlobeIcon aria-hidden="true" className={ICON} />,
      label: browser?.title === "" ? "Browser tab" : browser?.title,
      truncate: true,
    };
  }
  if (isPromptTab(tab)) {
    return {
      ...plain,
      close: () => dock.prompts.close(tab),
      closable: true,
      icon: <ScrollTextIcon aria-hidden="true" className={ICON} />,
      label: `Prompt · ${promptSessionOf(tab)}`,
      truncate: true,
    };
  }
  if (isScreenTab(tab)) {
    const screen = dock.registry.byKey.get(tab);
    const status = dock.state.screenStatus[tab];
    const ScreenIcon = screen === undefined ? null : SCREEN_ICONS[screen.icon];
    return {
      ...plain,
      badge: status?.badge,
      close: () => dock.screens.close(tab),
      closable: screen?.placement !== "resident",
      icon: ScreenIcon === null ? null : <ScreenIcon aria-hidden="true" className={ICON} />,
      label: screen?.title,
      subtitle: status?.subtitle,
    };
  }
  const item = itemOf(dock.state, tab);
  return {
    ...plain,
    close: () => dock.items.close(tab),
    closable: true,
    icon:
      item === null ? null : item.kind === "schedule" ? (
        <CalendarClockIcon aria-hidden="true" className={ICON} />
      ) : item.channels[0] === undefined ? (
        <ListTodoIcon aria-hidden="true" className={ICON} />
      ) : (
        <SourceMark channel={item.channels[0]} decorative={true} />
      ),
    item: item !== null,
    label: item?.title,
    truncate: item !== null,
  };
}

/** Where each arrow, Home and End move the shown tab, from the index `at` of the one shown now. */
const STEPS: Readonly<Record<string, (tabs: readonly Tab[], at: number) => Tab | undefined>> = {
  ArrowLeft: (tabs, at) => tabs[(at - 1 + tabs.length) % tabs.length],
  ArrowRight: (tabs, at) => tabs[(at + 1) % tabs.length],
  End: (tabs) => tabs.at(-1),
  Home: (tabs) => tabs[0],
};

/**
 * The dock's head: the tab strip on the header line, and at the outer edge Fold (the column) or Close (the sheet).
 * One tab stop for the strip: arrow keys move between tabs and show the one they land on, Home and End jump to the
 * ends, Delete closes a closable tab.
 */
export function DockTabs({ edge }: { readonly edge: "fold" | "close" }) {
  const dock = useDock();
  const buttons = useRef(new Map<Tab, HTMLButtonElement>());
  const launchable = dock.registry.launcher.filter(
    (entry) => !dock.state.screens.open.includes(entry.key),
  );
  useRevealActiveTab(buttons, dock.active, dock.tabs.length);
  useFocusRequest("tab", () => buttons.current.get(dock.active)?.focus());
  // Closing the shown tab shows the Dashboard, and the focus follows it there; closing another leaves both where they are.
  const closeTab = (tab: Tab, view: TabView) => {
    view.close();
    if (tab === dock.active) {
      buttons.current.get("dashboard")?.focus();
    }
  };
  const go = (tab: Tab | undefined) => {
    if (tab !== undefined) {
      dock.activate(tab);
      const button = buttons.current.get(tab);
      button?.focus();
      // A strip too narrow for its tabs scrolls: the one shown comes into view.
      button?.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = Object.hasOwn(STEPS, event.key) ? STEPS[event.key] : undefined;
    const shown = tabView(dock, dock.active);
    if (step !== undefined) {
      go(step(dock.tabs, dock.tabs.indexOf(dock.active)));
    } else if ((event.key === "Delete" || event.key === "Backspace") && shown.closable) {
      closeTab(dock.active, shown);
    } else {
      return;
    }
    event.preventDefault();
  };
  return (
    <div className={cn(HEADER_BAR, HEADER_INSET, "flex shrink-0 items-stretch bg-sidebar")}>
      {/* The keys belong to the tabs inside (one tab stop, roving tabindex); the list hears them bubble. `layoutScroll`:
          the underline and the tabs measure against the strip's own scroll. */}
      <m.div
        aria-label="Side panel"
        className="relative -ml-2.5 flex min-w-0 flex-1 items-stretch gap-0.5 overflow-x-auto [scrollbar-width:none]"
        layoutScroll={true}
        onKeyDown={onKeyDown}
        role="tablist"
      >
        {/* A tab that opens fades in; one that closes fades out of the flow at once while the others close up. */}
        <AnimatePresence initial={false} mode="popLayout">
          {dock.tabs.map((tab) => {
            const view = tabView(dock, tab);
            return (
              <DockTab
                buttons={buttons}
                current={tab === dock.active}
                key={tab}
                onActivate={() => dock.activate(tab)}
                onClose={() => closeTab(tab, view)}
                order={dock.tabs.join(" ")}
                tab={tab}
                view={view}
              />
            );
          })}
        </AnimatePresence>
      </m.div>
      <div className="ml-2 flex items-center">
        {launchable.length === 0 ? null : (
          <DropdownMenu>
            <DropdownMenuTrigger
              render={
                <HeaderIconButton icon={<PlusIcon aria-hidden="true" />} label="Open a screen" />
              }
            />
            <DropdownMenuContent align="end">
              {launchable.map((entry) => {
                const Icon = SCREEN_ICONS[entry.icon];
                return (
                  <DropdownMenuItem key={entry.key} onClick={() => dock.screens.open(entry.key)}>
                    <Icon aria-hidden="true" />
                    {entry.title}
                  </DropdownMenuItem>
                );
              })}
            </DropdownMenuContent>
          </DropdownMenu>
        )}
        {edge === "fold" ? (
          <HeaderIconButton
            icon={<PanelRightCloseIcon aria-hidden="true" />}
            label="Hide panel"
            onClick={dock.hide}
            tooltip={`Hide panel (${DOCK_SHORTCUT})`}
          />
        ) : (
          <SheetClose
            render={
              <Button
                aria-label="Close"
                className="text-muted-foreground"
                size="icon-header"
                variant="ghost"
              />
            }
          >
            <XIcon aria-hidden="true" />
          </SheetClose>
        )}
      </div>
    </div>
  );
}

/**
 * One tab of the strip, and its × when it closes. It fades in as it opens and out as it closes (out of the flow, inert),
 * and glides when the tabs before it change (`order`). The shown tab carries the strip's one underline, which travels
 * from the tab left to the tab picked (`layoutId`, the layout spring); a reader who asked for less motion sees it move
 * at once (`MotionConfig reducedMotion`).
 */
function DockTab({
  buttons,
  current,
  onActivate,
  onClose,
  order,
  ref,
  tab,
  view,
}: {
  readonly buttons: RefObject<Map<Tab, HTMLButtonElement>>;
  readonly current: boolean;
  readonly onActivate: () => void;
  readonly onClose: () => void;
  /** The strip's tabs, in order: when it changes, the tab measures where it now sits. */
  readonly order: string;
  /** Set by `AnimatePresence` (`popLayout`) to lift a closing tab out of the flow. */
  readonly ref?: Ref<HTMLSpanElement>;
  readonly tab: Tab;
  readonly view: TabView;
}) {
  const present = useIsPresent();
  return (
    <m.span
      animate={{ opacity: 1, transition: { duration: MOTION_DURATION_S, ease: MOTION_EASE } }}
      aria-hidden={present ? undefined : true}
      className="group/tab relative flex shrink-0 items-stretch text-muted-foreground"
      exit={{ opacity: 0, transition: { duration: MOTION_FAST_S, ease: MOTION_EASE } }}
      inert={!present}
      initial={{ opacity: 0 }}
      layout="position"
      layoutDependency={order}
      ref={ref}
      role="presentation"
      transition={{ layout: LAYOUT_SPRING }}
    >
      <Tip text={view.subtitle == null ? undefined : `${view.label} · ${view.subtitle}`}>
        <button
          aria-controls={panelId(tab)}
          aria-keyshortcuts={view.closable ? "Delete Backspace" : undefined}
          aria-selected={current}
          className={cn(
            "relative flex items-center gap-1.5 rounded-md px-2.5 text-sm font-medium outline-none hover:text-foreground focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-[-2px] focus-visible:outline-ring",
            // An item's tab drops its × on a phone: the sheet's Close is its one ×, and the item's panel closes
            // its row from inside (Escape), the focused tab from the keyboard (Delete).
            view.closable && (view.item ? "pr-1 max-md:pr-2.5" : "pr-1"),
            current && "font-semibold text-foreground",
          )}
          id={tabId(tab)}
          onClick={onActivate}
          ref={(el) => {
            if (el === null) {
              buttons.current.delete(tab);
            } else {
              buttons.current.set(tab, el);
            }
          }}
          role="tab"
          tabIndex={current ? 0 : -1}
          type="button"
        >
          {current ? (
            <m.span
              aria-hidden="true"
              className="absolute inset-x-2.5 -bottom-px h-0.5 rounded-t-full bg-primary"
              layoutDependency={tab}
              layoutId="dock-tab-underline"
              transition={{ layout: LAYOUT_SPRING }}
            />
          ) : null}
          {view.icon}
          <span className={cn(view.truncate && "max-w-40 truncate")}>{view.label}</span>
          {view.badge == null ? null : (
            <span className="rounded-sm bg-muted px-1.5 text-2xs font-semibold text-muted-foreground tabular-nums">
              <span aria-hidden="true">
                {view.badge.count === null ? null : <Count value={view.badge.count} />}
              </span>
              <span className="sr-only">
                {" "}
                {view.badge.count} {view.badge.label}
              </span>
            </span>
          )}
        </button>
      </Tip>
      {view.closable ? (
        <Tip text={`Close ${view.label} (Delete)`}>
          <button
            aria-hidden="true"
            // Hidden from assistive tech: a tablist holds tabs only; the focused tab's Delete closes it.
            className={cn(
              "my-auto grid size-6 place-items-center rounded-sm text-subtle-foreground hover:bg-muted hover:text-foreground pointer-coarse:size-11",
              // Only the shown tab, or the one under the pointer, shows its ×; a touch screen always does.
              !current &&
                "opacity-0 group-hover/tab:opacity-100 focus-visible:opacity-100 pointer-coarse:opacity-100",
              view.item && "max-md:hidden",
            )}
            onClick={onClose}
            tabIndex={-1}
            type="button"
          >
            <XIcon className="size-3" />
          </button>
        </Tip>
      ) : null}
    </m.span>
  );
}
