import type { Snapshot } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { fn } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { withDock, withDockFrame } from "../../../.storybook/dock";
import { graphSnapshot } from "./graph/fixtures";
import type { TasksMode } from "./graph/graphStore";
import { TICKETS_VIEW, TicketsPage } from "./TicketsPage";

/** The fixed clock the page's ages read. */
const NOW = Date.parse("2026-12-19T02:10:00Z");
const SNAPSHOT = graphSnapshot(30, { projects: true });
/** Every ticket closed: the graph has nothing open to draw. */
const ALL_CLOSED: Snapshot = {
  ...SNAPSHOT,
  blockers: [],
  table: {
    ...SNAPSHOT.table,
    subjects: SNAPSHOT.table.subjects.map((s) => ({ ...s, closed: "2026-12-19T01:00:00Z" })),
  },
};

/** The page with its mode, view and open ticket held in state, as the route holds them in the URL. */
function Page({
  initial,
  snapshot = SNAPSHOT,
}: {
  readonly initial: TasksMode;
  readonly snapshot?: Snapshot;
}) {
  const [mode, setMode] = useState<TasksMode>(initial);
  const [view, setView] = useState(TICKETS_VIEW);
  const [shown, setShown] = useState<string | null>(null);
  return (
    <TicketsPage
      hrefOf={() => "#"}
      hrefOfTicket={() => "#"}
      mode={mode}
      now={NOW}
      onMode={setMode}
      onView={setView}
      open={fn()}
      project="/test/workspace"
      readAt={NOW}
      show={setShown}
      shown={shown}
      snapshot={snapshot}
      view={view}
    />
  );
}

/** The snapshot with the Graph view's experimental flag off. */
const GRAPH_OFF = { ...SNAPSHOT, sections: { ...SNAPSHOT.sections, graph: false } };

const meta = {
  args: {
    hrefOf: () => "#",
    hrefOfTicket: () => "#",
    now: NOW,
    onView: fn(),
    open: fn(),
    project: "/test/workspace",
    readAt: NOW,
    show: fn(),
    shown: null,
    snapshot: SNAPSHOT,
    view: TICKETS_VIEW,
  },
  component: TicketsPage,
  decorators: [withDockFrame, withPage, withDock],
  parameters: { api: { "GET /api/snapshot": SNAPSHOT }, layout: "fullscreen" },
  title: "Pages/Sessions/TicketsPageGraph",
} satisfies Meta<typeof TicketsPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The Table | Graph switch in the header, on the Table. */
export const TableMode: Story = { render: () => <Page initial="table" /> };

/** The same page on the Graph: the pulse's counts are buttons that light their class. */
export const GraphMode: Story = { render: () => <Page initial="graph" /> };
export const GraphModeDark: Story = {
  globals: { theme: "dark" },
  render: () => <Page initial="graph" />,
};

/** The Graph with every ticket closed: the empty state, centred in the canvas. */
export const GraphModeEmpty: Story = {
  render: () => <Page initial="graph" snapshot={ALL_CLOSED} />,
};
export const GraphModeEmptyDark: Story = {
  globals: { theme: "dark" },
  render: () => <Page initial="graph" snapshot={ALL_CLOSED} />,
};

/** The Graph view's experimental flag off: no switch in the header, and the table though the stored view is Graph. */
export const GraphFlagOff: Story = { render: () => <Page initial="graph" snapshot={GRAPH_OFF} /> };
