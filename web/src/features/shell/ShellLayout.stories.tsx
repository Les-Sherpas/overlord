import type { Snapshot } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { fn } from "storybook/test";
import { TICKETS_VIEW, TicketsPage } from "@/features/sessions/TicketsPage";
import { STORY_PROJECT, withDock } from "../../../.storybook/dock";
import { ShellWorld, StoryRail, StoryStrip, StoryTabBar } from "../../../.storybook/shell";
import { ShellLayout } from "./ShellLayout";

const NOW = 1_800_000_020_000;
const SNAPSHOT: Snapshot = snapshotOf(fixture);

/** The Tasks page as the window's page, its view and its open row held here. */
function Tasks() {
  const [shown, setShown] = useState<string | null>(null);
  const [view, setView] = useState(TICKETS_VIEW);
  return (
    <TicketsPage
      hrefOf={() => "#"}
      hrefOfTicket={() => "#"}
      now={NOW}
      onView={setView}
      open={fn()}
      project={STORY_PROJECT}
      readAt={NOW}
      show={setShown}
      shown={shown}
      snapshot={SNAPSHOT}
      view={view}
    />
  );
}

const meta = {
  args: {
    children: <Tasks />,
    rail: <StoryRail pathname="/tasks" />,
    strip: <StoryStrip pathname="/tasks" />,
    tabBar: <StoryTabBar pathname="/tasks" />,
  },
  component: ShellLayout,
  decorators: [
    (Story) => (
      <ShellWorld>
        <Story />
      </ShellWorld>
    ),
    withDock,
  ],
  parameters: {
    api: {
      "GET /api/agent-counts": { agents: 5, sessions: 6, subagents: 3 },
      "GET /api/tickets/fix-login/history": { entries: [], head: null, next_before: null },
    },
    controls: { disable: true },
    docs: { story: { inline: false } },
    layout: "fullscreen",
  },
  title: "Templates/Shell/ShellLayout",
} satisfies Meta<typeof ShellLayout>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The whole window on the Tasks page: the rail, the pulse over the table, the dock beside it, the footer strip. */
export const OnTasks: Story = {};

/** The same window in the dark theme. */
export const OnTasksDark: Story = { globals: { theme: "dark" } };

/** On a phone: the page above the tab bar, the rail behind its More, no strip. */
export const OnAPhone: Story = { globals: { viewport: { isRotated: false, value: "mobile1" } } };

/** Long names in the rail: the workspace's and an open session's end on an ellipsis at any width the rail is dragged to. */
export const LongNames: Story = {
  args: {
    rail: (
      <StoryRail
        pathname="/sessions/configurer-la-telemetrie-overlord-et-les-traces-grafana"
        workspace="Gentle Paradise of the very long workspace names"
      />
    ),
  },
};
