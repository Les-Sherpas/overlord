import type { PulseClass } from "@overlord/core/sessions/attention";
import { panelRows } from "@overlord/core/sessions/rows";
import type { GraphGroup } from "@overlord/core/sessions/taskGraph";
import { taskGraphOf } from "@overlord/core/sessions/taskGraph";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useMemo, useState } from "react";
import { expect, userEvent, within } from "storybook/test";
import { type GraphFixtureSize, graphSnapshot } from "./fixtures";
import { GraphGroupBy, GraphLegend } from "./GraphChrome";
import { TaskGraphView } from "./TaskGraphView";

/** The view over the mock board at `size` tasks, with its group, pin and lit class held in state as the page holds them. */
function Graph({
  size,
  projects = false,
  group: first = "repo",
  pinned: firstPin = null,
  lit: firstLit = null,
  phone = false,
  reduced = false,
}: {
  readonly size: GraphFixtureSize;
  readonly projects?: boolean;
  readonly group?: GraphGroup;
  readonly pinned?: string | null;
  readonly lit?: PulseClass | null;
  readonly phone?: boolean;
  readonly reduced?: boolean;
}) {
  const graph = useMemo(() => {
    const snapshot = graphSnapshot(size, { projects });
    return taskGraphOf(snapshot, panelRows(snapshot));
  }, [size, projects]);
  const [group, setGroup] = useState(first);
  const [pinned, setPinned] = useState(firstPin);
  const [lit, setLit] = useState(firstLit);
  return (
    <div className="flex flex-col gap-3 p-4">
      <div className="flex items-center justify-between">
        <GraphGroupBy group={group} hasProjects={projects} onGroup={setGroup} />
        <GraphLegend vocab={{}} />
      </div>
      <TaskGraphView
        graph={graph}
        group={group}
        waits={{ now: 1_800_000_020_000, titles: new Map(), vocab: {} }}
        lit={lit}
        onLit={setLit}
        onPin={setPinned}
        phone={phone}
        pinned={pinned}
        reduced={reduced}
        vocab={{}}
        workspace={`story-${size}-${phone}`}
      />
    </div>
  );
}

const meta = {
  component: Graph,
  parameters: { layout: "fullscreen" },
  title: "Pages/Sessions/TaskGraphView",
} satisfies Meta<typeof Graph>;

export default meta;
type Story = StoryObj<typeof meta>;

/** 10 tasks: the migrations.rs merge chain, a Parole go-live that waits on three, what waits on you. */
export const Ten: Story = { args: { size: 10 } };
export const TenDark: Story = { args: { size: 10 }, globals: { theme: "dark" } };

/** 30 tasks: hulls per repository, the stuck, idle and asking-you dots ringed. */
export const Thirty: Story = { args: { size: 30 } };
export const ThirtyDark: Story = { args: { size: 30 }, globals: { theme: "dark" } };

/** 60 tasks: past 30, quiet labels are left to hover. */
export const Sixty: Story = { args: { size: 60 } };
export const SixtyDark: Story = { args: { size: 60 }, globals: { theme: "dark" } };

/** Grouped by shared file: the migrations.rs chain in one hull, tasks that share nothing in the middle. */
export const SharedFiles: Story = { args: { group: "files", size: 30 } };

/** Grouped by project, once the API serves `project` and `follows`: a closed predecessor shows as a ghost. */
export const ByProject: Story = { args: { group: "project", projects: true, size: 30 } };
export const ByProjectDark: Story = {
  args: { group: "project", projects: true, size: 30 },
  globals: { theme: "dark" },
};

/** A task pinned: its whole chain stays lit, up and down, while the rest dims. */
export const Pinned: Story = { args: { pinned: "blocker-history", size: 30 } };

/** The pulse's "down" count lit: only the tasks it counts keep their colour. */
export const LitDown: Story = { args: { lit: "down", size: 30 } };

/** Reduced motion: the simulation runs to rest unseen and the settled graph fades in. */
export const ReducedMotion: Story = { args: { reduced: true, size: 30 } };

/** A phone: one scrolling column, the needs-a-look list folded. */
export const OnAPhone: Story = {
  args: { phone: true, size: 30 },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};
export const OnAPhoneDark: Story = {
  args: { phone: true, size: 30 },
  globals: { theme: "dark", viewport: { isRotated: false, value: "mobile1" } },
};

/** Hovering a dot floats its card; the card names what the task waits on by task name. */
export const Hover: Story = {
  args: { reduced: true, size: 30 },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.hover(await canvas.findByRole("button", { name: "Store follows on tickets" }));
    await expect(canvasElement.querySelector('[data-slot="graph-card"]')).toBeTruthy();
  },
};
