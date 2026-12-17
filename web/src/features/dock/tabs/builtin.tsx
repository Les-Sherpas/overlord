import type {
  BrowserTab,
  ItemTab,
  PromptTab,
  ScreenTab,
  Tab,
  TerminalTab,
} from "@overlord/core/dock/state";
import { BellIcon, type LucideIcon } from "lucide-react";
import type { DockApi } from "../DockProvider";
import { dockText } from "../dock.i18n";

/** The tabs the dock always knows by name; every other tab kind is a prefixed key (item, terminal, browser, prompt, screen). */
export type BuiltinTab = Exclude<Tab, ItemTab | TerminalTab | BrowserTab | PromptTab | ScreenTab>;

/** What the strip draws and does for one built-in tab. */
export type BuiltinTabStrip = {
  readonly label: () => string;
  readonly Icon: LucideIcon | null;
  /** Closes the tab; null for the Dashboard, which stays. */
  readonly close: ((dock: DockApi) => void) | null;
};

/** One entry per built-in tab: a new one fails to compile until the strip knows it (the dock's bodies are `BODIES`). */
export const BUILTIN_TABS: Readonly<Record<BuiltinTab, BuiltinTabStrip>> = {
  artifacts: {
    close: (dock) => dock.closeArtifacts(),
    Icon: null,
    label: () => dockText("artifacts"),
  },
  dashboard: { close: null, Icon: null, label: () => dockText("dashboard") },
  files: { close: (dock) => dock.closeFiles(), Icon: null, label: () => dockText("files") },
  notifications: {
    close: (dock) => dock.closeNotifications(),
    Icon: BellIcon,
    label: () => dockText("notifications"),
  },
};

export function isBuiltinTab(tab: Tab): tab is BuiltinTab {
  return Object.hasOwn(BUILTIN_TABS, tab);
}
