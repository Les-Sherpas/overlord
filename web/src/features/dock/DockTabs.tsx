import { messageOf } from "@overlord/api/errors";
import { useBriefAsks } from "@overlord/core/brief/useBriefPanel";
import {
  isPromptTab,
  isScreenTab,
  isTerminalTab,
  itemOf,
  promptSessionOf,
  type Tab,
  terminalOf,
} from "@overlord/core/dock/state";
import { reasonParts } from "@overlord/core/notify/words";
import { cn } from "cn";
import {
  BellIcon,
  ListTodoIcon,
  PanelRightCloseIcon,
  PlusIcon,
  ScrollTextIcon,
  SquareTerminalIcon,
  XIcon,
} from "lucide-react";
import { type KeyboardEvent, useEffect, useRef } from "react";
import { SourceMark } from "@/components/SourceMark";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { SheetClose } from "@/components/ui/sheet";
import { postNotice } from "@/features/notify/notify";
import { SCREEN_ICONS } from "@/features/plugins/screenIcons";
import { HEADER_BAR, HEADER_INSET } from "@/features/shell/PageHeader";
import { useDock, useFocusRequest } from "./DockProvider";
import { DOCK_SHORTCUT } from "./shortcut";

const LABEL = {
  artifacts: "Artifacts",
  brief: "Brief",
  files: "Files",
  notifications: "Notifications",
} as const;

export const tabId = (tab: Tab) => `dock-tab-${tab}`;
export const panelId = (tab: Tab) => `dock-panel-${tab}`;

/**
 * The dock's head: the tab strip on the header line, and at the outer edge Fold (the column) or Close (the sheet).
 * One tab stop for the strip: arrow keys move between tabs and show the one they land on, Home and End jump to the
 * ends, Delete closes a closable tab. The Brief tab carries the main session's ask count; it moves nothing.
 */
export function DockTabs({ edge }: { readonly edge: "fold" | "close" }) {
  const dock = useDock();
  const asks = useBriefAsks(dock.main, dock.project);
  const buttons = useRef(new Map<Tab, HTMLButtonElement>());
  // Brief and the resident plugin screens stay; every other tab closes from the strip.
  const isClosable = (tab: Tab) =>
    tab !== "brief" &&
    !(isScreenTab(tab) && dock.registry.byKey.get(tab)?.placement === "resident");
  const launchable = dock.registry.launcher.filter(
    (entry) => !dock.state.screens.open.includes(entry.key),
  );
  // A strip too narrow for its tabs scrolls: a tab that becomes the shown one (opened, picked, a row's link) comes into
  // view, and the strip stays at its start whenever the shown tab fits from there, so the first tab is never cut.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a tab opened or closed changes what fits; the strip is read from the DOM.
  useEffect(() => {
    const tab = buttons.current.get(dock.active)?.parentElement;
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
  }, [dock.active, dock.tabs.length]);
  useFocusRequest("tab", () => buttons.current.get(dock.active)?.focus());
  // Closing the shown tab shows the Brief, and the focus follows it there; closing another leaves both where they are.
  const closeTab = (tab: Tab) => {
    if (tab === "files") {
      dock.closeFiles();
    } else if (tab === "artifacts") {
      dock.closeArtifacts();
    } else if (tab === "notifications") {
      dock.closeNotifications();
    } else if (isTerminalTab(tab)) {
      dock.terminals.close(tab).catch((error: unknown) =>
        postNotice({
          ...reasonParts(messageOf(error)),
          area: "Actions",
          kind: "error",
          title: "Couldn't end the terminal's shell",
        }),
      );
    } else if (isPromptTab(tab)) {
      dock.prompts.close(tab);
    } else if (isScreenTab(tab)) {
      dock.screens.close(tab);
    } else if (tab !== "brief") {
      dock.items.close(tab);
    }
    if (tab === dock.active) {
      buttons.current.get("brief")?.focus();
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
    const at = dock.tabs.indexOf(dock.active);
    if (event.key === "ArrowRight") {
      go(dock.tabs[(at + 1) % dock.tabs.length]);
    } else if (event.key === "ArrowLeft") {
      go(dock.tabs[(at - 1 + dock.tabs.length) % dock.tabs.length]);
    } else if (event.key === "Home") {
      go(dock.tabs[0]);
    } else if (event.key === "End") {
      go(dock.tabs.at(-1));
    } else if ((event.key === "Delete" || event.key === "Backspace") && isClosable(dock.active)) {
      closeTab(dock.active);
    } else {
      return;
    }
    event.preventDefault();
  };
  return (
    <div className={cn(HEADER_BAR, HEADER_INSET, "flex shrink-0 items-stretch bg-sidebar")}>
      {/* The keys belong to the tabs inside (one tab stop, roving tabindex); the list hears them bubble. */}
      <div
        aria-label="Side panel"
        className="relative -ml-2.5 flex min-w-0 flex-1 items-stretch gap-0.5 overflow-x-auto [scrollbar-width:none]"
        onKeyDown={onKeyDown}
        role="tablist"
      >
        {dock.tabs.map((tab) => {
          const current = tab === dock.active;
          const item = itemOf(dock.state, tab);
          const terminal = terminalOf(dock.state, tab);
          const prompt = isPromptTab(tab) ? promptSessionOf(tab) : null;
          const screen = isScreenTab(tab) ? dock.registry.byKey.get(tab) : undefined;
          const status = isScreenTab(tab) ? dock.state.screenStatus[tab] : undefined;
          const ScreenIcon = screen === undefined ? null : SCREEN_ICONS[screen.icon];
          const label =
            item?.title ??
            terminal?.title ??
            (prompt === null ? null : `Prompt · ${prompt}`) ??
            screen?.title ??
            LABEL[tab as keyof typeof LABEL];
          return (
            <span
              className="group/tab relative flex shrink-0 items-stretch text-muted-foreground"
              key={tab}
              role="presentation"
            >
              <button
                aria-controls={panelId(tab)}
                aria-keyshortcuts={isClosable(tab) ? "Delete Backspace" : undefined}
                aria-selected={current}
                className={cn(
                  "relative flex items-center gap-1.5 rounded-md px-2.5 text-sm font-medium outline-none hover:text-foreground focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-ring",
                  // An item's tab drops its × on a phone: the sheet's Close is its one ×, and the item's panel closes
                  // its row from inside (Escape), the focused tab from the keyboard (Delete).
                  isClosable(tab) && (item === null ? "pr-1" : "pr-1 max-md:pr-2.5"),
                  current &&
                    "font-semibold text-foreground after:absolute after:inset-x-2.5 after:-bottom-px after:h-0.5 after:rounded-t-full after:bg-primary",
                )}
                id={tabId(tab)}
                onClick={() => dock.activate(tab)}
                ref={(el) => {
                  if (el === null) {
                    buttons.current.delete(tab);
                  } else {
                    buttons.current.set(tab, el);
                  }
                }}
                role="tab"
                tabIndex={current ? 0 : -1}
                title={status?.subtitle == null ? undefined : `${label} · ${status.subtitle}`}
                type="button"
              >
                {ScreenIcon === null ? null : (
                  <ScreenIcon aria-hidden="true" className="size-4 shrink-0" />
                )}
                {tab === "notifications" ? (
                  <BellIcon aria-hidden="true" className="size-4 shrink-0" />
                ) : null}
                {terminal === null ? null : (
                  <SquareTerminalIcon aria-hidden="true" className="size-4 shrink-0" />
                )}
                {prompt === null ? null : (
                  <ScrollTextIcon aria-hidden="true" className="size-4 shrink-0" />
                )}
                {item === null ? null : item.channels[0] === undefined ? (
                  <ListTodoIcon aria-hidden="true" className="size-4 shrink-0" />
                ) : (
                  <SourceMark channel={item.channels[0]} decorative={true} />
                )}
                <span
                  className={cn(
                    (item !== null || terminal !== null || prompt !== null) && "max-w-40 truncate",
                  )}
                >
                  {label}
                </span>
                {status?.badge == null ? null : (
                  <span className="rounded-sm bg-muted px-1.5 text-2xs font-semibold text-muted-foreground tabular-nums">
                    <span aria-hidden="true">
                      {status.badge.count === null ? null : <Count value={status.badge.count} />}
                    </span>
                    <span className="sr-only">
                      {" "}
                      {status.badge.count} {status.badge.label}
                    </span>
                  </span>
                )}
                {tab === "brief" && asks.count > 0 ? (
                  <span className="rounded-sm bg-warn-soft px-1.5 text-2xs font-semibold text-warn tabular-nums">
                    {/* The rolling digits are drawn for the eye; the words below say the number. */}
                    <span aria-hidden="true">
                      <Count value={asks.count} />
                    </span>
                    <span className="sr-only">
                      {" "}
                      {asks.count} {asks.label} waiting on you
                    </span>
                  </span>
                ) : null}
              </button>
              {isClosable(tab) ? (
                <button
                  aria-hidden="true"
                  // Hidden from assistive tech: a tablist holds tabs only; the focused tab's Delete closes it.
                  className={cn(
                    "my-auto grid size-6 place-items-center rounded-sm text-subtle-foreground hover:bg-muted hover:text-foreground pointer-coarse:size-11",
                    // Only the shown tab, or the one under the pointer, shows its ×; a touch screen always does.
                    !current &&
                      "opacity-0 group-hover/tab:opacity-100 focus-visible:opacity-100 pointer-coarse:opacity-100",
                    item !== null && "max-md:hidden",
                  )}
                  onClick={() => closeTab(tab)}
                  tabIndex={-1}
                  title={`Close ${label} (Delete)`}
                  type="button"
                >
                  <XIcon className="size-3" />
                </button>
              ) : null}
            </span>
          );
        })}
      </div>
      <div className="ml-2 flex items-center">
        {launchable.length === 0 ? null : (
          <DropdownMenu>
            <DropdownMenuTrigger
              render={
                <Button
                  aria-label="Open a screen"
                  className="text-muted-foreground"
                  size="icon-header"
                  title="Open a screen"
                  variant="ghost"
                />
              }
            >
              <PlusIcon aria-hidden="true" />
            </DropdownMenuTrigger>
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
          <Button
            aria-label="Hide panel"
            className="text-muted-foreground"
            onClick={dock.hide}
            size="icon-header"
            title={`Hide panel (${DOCK_SHORTCUT})`}
            variant="ghost"
          >
            <PanelRightCloseIcon aria-hidden="true" />
          </Button>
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
