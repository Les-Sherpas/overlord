import { useBriefWaiting } from "@overlord/core/brief/useBriefPanel";
import type {
  BrowserTab,
  ItemTab,
  PromptTab,
  ScreenTab,
  Tab,
  TerminalTab,
} from "@overlord/core/dock/state";
import { BellIcon, type LucideIcon } from "lucide-react";
import type { ComponentType } from "react";
import { Count } from "@/components/ui/count";
import { type DockApi, useDock } from "../DockProvider";

/** The tabs the dock always knows by name; every other tab kind is a prefixed key (item, terminal, browser, prompt, screen). */
export type BuiltinTab = Exclude<Tab, ItemTab | TerminalTab | BrowserTab | PromptTab | ScreenTab>;

/** What the strip draws and does for one built-in tab. */
export type BuiltinTabStrip = {
  readonly label: string;
  readonly Icon: LucideIcon | null;
  /** Closes the tab; null for the Brief, which stays. */
  readonly close: ((dock: DockApi) => void) | null;
  /** The tab's badge, drawn after its label; null for none. */
  readonly Badge: ComponentType | null;
};

/** The Brief tab's count of what waits on the owner there (asks, stalled sessions, approvals); nothing while none wait. */
function BriefWaitingBadge() {
  const dock = useDock();
  const asks = useBriefWaiting(dock.main, dock.project);
  return asks.count > 0 ? (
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
  ) : null;
}

/** One entry per built-in tab: a new one fails to compile until the strip knows it (the dock's bodies are `BODIES`). */
export const BUILTIN_TABS: Readonly<Record<BuiltinTab, BuiltinTabStrip>> = {
  artifacts: {
    Badge: null,
    close: (dock) => dock.closeArtifacts(),
    Icon: null,
    label: "Artifacts",
  },
  brief: { Badge: BriefWaitingBadge, close: null, Icon: null, label: "Brief" },
  files: { Badge: null, close: (dock) => dock.closeFiles(), Icon: null, label: "Files" },
  notifications: {
    Badge: null,
    close: (dock) => dock.closeNotifications(),
    Icon: BellIcon,
    label: "Notifications",
  },
};

export function isBuiltinTab(tab: Tab): tab is BuiltinTab {
  return Object.hasOwn(BUILTIN_TABS, tab);
}
