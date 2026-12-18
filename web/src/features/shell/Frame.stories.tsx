import type { Snapshot } from "@overlord/api/client/types.gen";
import { StreamStateContext } from "@overlord/api/shell/useChangeStream";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { MainState } from "@overlord/core/shell/mainState";
import type { RailLink } from "@overlord/core/shell/useShell";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { fn } from "storybook/test";
import { PAGE_MARGIN } from "@/components/page/PageHeader";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import { DockFrame } from "@/features/dock/Dock";
import { TICKETS_VIEW, TicketsPage } from "@/features/sessions/TicketsPage";
import { withDock } from "../../../.storybook/dock";
import { SidebarRailPanel } from "./SidebarRailPanel";
import { StatusStrip } from "./StatusStrip";

const PROJECT = "/test/workspace";
const NOW = 1_800_000_020_000;
const SNAPSHOT: Snapshot = snapshotOf(fixture);

const MAIN: MainState = { asks: 1, name: "Lead", state: "Working", tone: "working" };

const LINKS: readonly RailLink[] = [
  { alarm: 1, count: 3, label: "Tasks", tip: null, to: "/tasks", words: null },
  { alarm: 0, count: 2, label: "Messages", tip: null, to: "/messages", words: null },
  { alarm: 0, count: 3, label: "Notes", tip: null, to: "/notes", words: null },
  { alarm: 0, count: 1, label: "Processes", tip: null, to: "/processes", words: null },
  { alarm: 0, count: 2, label: "Roles & jobs", tip: null, to: "/roles", words: null },
  { alarm: 0, count: null, label: "Schedules", tip: null, to: "/schedules", words: null },
];

/**
 * The signed-in window as `Shell` lays it out: the rail, the Tasks page with its dock, the footer strip. `child` is the
 * session named under Tasks while its chat is open; `workspace` the name the rail's head shows.
 */
function Window({
  child = null,
  workspace = "Brisk Harbor",
}: {
  readonly child?: string | null;
  readonly workspace?: string;
}) {
  const [shown, setShown] = useState<string | null>(null);
  const [view, setView] = useState(TICKETS_VIEW);
  return (
    <StreamStateContext.Provider value={{ lostSince: null }}>
      <SidebarProvider className="h-svh flex-col bg-card">
        <div className="relative flex min-h-0 w-full flex-1">
          <SidebarRailPanel
            child={child}
            links={LINKS}
            main={MAIN}
            mainWord="Lead"
            onHome={false}
            pathname="/tasks"
            project={PROJECT}
            section="/tasks"
            vocab={{}}
            workspace={workspace}
          />
          <SidebarInset className="min-w-0 overflow-clip">
            <DockFrame>
              <div className="min-h-0 flex-1 overflow-y-auto" style={{ padding: PAGE_MARGIN }}>
                <TicketsPage
                  hrefOf={() => "#"}
                  hrefOfTicket={() => "#"}
                  now={NOW}
                  readAt={NOW}
                  onView={setView}
                  open={fn()}
                  project={PROJECT}
                  show={setShown}
                  shown={shown}
                  snapshot={SNAPSHOT}
                  view={view}
                />
              </div>
            </DockFrame>
          </SidebarInset>
        </div>
        <StatusStrip onSettings={fn()} project={PROJECT} session="Lead" />
      </SidebarProvider>
    </StreamStateContext.Provider>
  );
}

const meta = {
  component: Window,
  decorators: [withDock],
  parameters: {
    api: {
      "GET /api/agent-counts": { agents: 5, sessions: 6, subagents: 3 },
      "GET /api/tickets/fix-login/history": { entries: [], head: null, next_before: null },
    },
    docs: { story: { inline: false } },
    layout: "fullscreen",
  },
  title: "Features/Shell/Frame",
} satisfies Meta<typeof Window>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The whole window on the Tasks page: the rail, the pulse over the table, the dock beside it, the footer strip. */
export const Tasks: Story = {};

/** The same window in the dark theme. */
export const TasksDark: Story = { globals: { theme: "dark" } };

/** Long names in the rail: the workspace's and an open session's end on an ellipsis at any width the rail is dragged to. */
export const LongNames: Story = {
  args: {
    child: "configurer-la-telemetrie-overlord-et-les-traces-grafana",
    workspace: "Gentle Paradise of the very long workspace names",
  },
};
