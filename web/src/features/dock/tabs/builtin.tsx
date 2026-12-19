import type {
  BrowserTab,
  ItemTab,
  PromptTab,
  ScreenTab,
  Tab,
  TerminalTab,
} from "@overlord/core/dock/state";
import { BellIcon, CircleQuestionMarkIcon, type LucideIcon, OctagonAlertIcon } from "lucide-react";
import type { DockApi } from "../DockProvider";

/** The tabs the dock always knows by name; every other tab kind is a prefixed key (item, terminal, browser, prompt, screen). */
export type BuiltinTab = Exclude<Tab, ItemTab | TerminalTab | BrowserTab | PromptTab | ScreenTab>;

/** What the strip draws and does for one built-in tab. */
export type BuiltinTabStrip = {
  readonly label: string;
  readonly Icon: LucideIcon | null;
  /** Closes the tab; null for the Dashboard, which stays. */
  readonly close: ((dock: DockApi) => void) | null;
};

/** One entry per built-in tab: a new one fails to compile until the strip knows it (the dock's bodies are `BODIES`). */
export const BUILTIN_TABS: Readonly<Record<BuiltinTab, BuiltinTabStrip>> = {
  blockers: {
    close: (dock) => dock.readers.close("blockers"),
    Icon: OctagonAlertIcon,
    label: "Blockers",
  },
  questions: {
    close: (dock) => dock.readers.close("questions"),
    Icon: CircleQuestionMarkIcon,
    label: "Questions",
  },
  artifacts: {
    close: (dock) => dock.closeArtifacts(),
    Icon: null,
    label: "Artifacts",
  },
  dashboard: { close: null, Icon: null, label: "Dashboard" },
  files: { close: (dock) => dock.closeFiles(), Icon: null, label: "Files" },
  notifications: {
    close: (dock) => dock.closeNotifications(),
    Icon: BellIcon,
    label: "Notifications",
  },
};

export function isBuiltinTab(tab: Tab): tab is BuiltinTab {
  return Object.hasOwn(BUILTIN_TABS, tab);
}
