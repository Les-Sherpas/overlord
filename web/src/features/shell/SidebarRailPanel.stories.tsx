import type { MainState } from "@overlord/core/shell/mainState";
import type { RailLink } from "@overlord/core/shell/useShell";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { SidebarProvider } from "@/components/ui/sidebar";
import { SidebarRailPanel } from "./SidebarRailPanel";

const IDLE: MainState = { asks: 0, name: "SquishyLeavitt", state: "Idle", tone: "idle" };

/** The rail's links as the shell builds them: every page is always there, only its count changes. */
function links(counts: {
  readonly alarm: number;
  readonly inbox: number | null;
  readonly processes: number | null;
  readonly roles: number | null;
  readonly tasks: number;
}): readonly RailLink[] {
  return [
    {
      alarm: counts.alarm,
      count: counts.tasks,
      label: "Tasks",
      tip: null,
      to: "/tasks",
      words: null,
    },
    { alarm: 0, count: counts.inbox, label: "Messages", tip: null, to: "/messages", words: null },
    { alarm: 0, count: 3, label: "Notes", tip: null, to: "/notes", words: null },
    {
      alarm: 0,
      count: counts.processes,
      label: "Processes",
      tip: null,
      to: "/processes",
      words: null,
    },
    {
      alarm: 0,
      count: counts.roles,
      label: "Roles & jobs",
      tip: null,
      to: "/roles",
      words: null,
    },
    { alarm: 0, count: null, label: "Schedules", tip: null, to: "/schedules", words: null },
  ];
}

const NONE = links({ alarm: 0, inbox: null, processes: null, roles: null, tasks: 0 });

/**
 * The rail as the shell draws it, open or folded to its icons. The rail's rhythm is one 32px item (44px on a touch
 * screen) and one 4px gap between every two items, a group's label a 24px band that is gone when folded.
 */
function InRail({
  child,
  current,
  links: pages,
  main,
  open,
}: {
  readonly child: string | null;
  readonly current: string;
  readonly links: readonly RailLink[];
  readonly main: MainState;
  readonly open: boolean;
}) {
  return (
    <SidebarProvider className="min-h-[34rem]" defaultOpen={open}>
      <SidebarRailPanel
        child={child}
        links={pages}
        main={main}
        mainWord="Lead"
        onHome={current === "/"}
        pathname={current}
        project="/test/workspace"
        section={child === null ? current : "/tasks"}
        vocab={{}}
        workspace="Brisk Harbor"
      />
    </SidebarProvider>
  );
}

/** Every row the rail lays out, top to bottom: an item, a child row or the group's label. */
function railRows(root: HTMLElement): DOMRect[] {
  return [
    ...root.querySelectorAll(
      "[data-sidebar=menu-button],[data-sidebar=menu-sub-button],[data-slot=sidebar-group-label]",
    ),
  ]
    .map((element) => element.getBoundingClientRect())
    .filter((rect) => rect.height > 0)
    .sort((a, b) => a.top - b.top);
}

/** The one rhythm (DESIGN.md, Navigation): every item the same height, every two rows the same gap, the head and the
 *  first item that same gap apart, and the folded label out of the flow rather than a negative margin over its
 *  neighbour. Folded, no count is drawn on any icon. */
async function expectOneRhythm(canvasElement: HTMLElement, open: boolean): Promise<void> {
  const rows = railRows(canvasElement);
  expect(rows.length).toBeGreaterThan(5);
  const items = [
    ...canvasElement.querySelectorAll("[data-sidebar=menu-button],[data-sidebar=menu-sub-button]"),
  ].map((element) => element.getBoundingClientRect().height);
  expect(new Set(items.map((height) => Math.round(height)))).toEqual(new Set([32]));
  const head = canvasElement.querySelector("[data-slot=sidebar-header]")?.getBoundingClientRect();
  const gaps = rows.map((row, index) =>
    Math.round(row.top - (index === 0 ? (head?.bottom ?? 0) : (rows[index - 1]?.bottom ?? 0))),
  );
  expect(new Set(gaps)).toEqual(new Set([4]));
  const label = canvasElement.querySelector<HTMLElement>("[data-slot=sidebar-group-label]");
  expect(label === null ? null : Math.round(label.getBoundingClientRect().height)).toBe(
    open ? 24 : 0,
  );
  if (!open) {
    const drawn = [...canvasElement.querySelectorAll("[data-rail-count]")].filter(
      (count) => count.getBoundingClientRect().width > 1,
    );
    expect(drawn).toEqual([]);
  }
}

const meta = {
  args: { child: null, current: "/tasks", links: NONE, main: IDLE, open: true },
  component: InRail,
  parameters: { docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Features/Shell/Rail",
} satisfies Meta<typeof InRail>;

export default meta;
type Story = StoryObj<typeof meta>;

/** No count anywhere: the items alone, one gap apart, the label between the home and the pages. */
export const NoCounts: Story = {
  play: async ({ canvasElement }) => expectOneRhythm(canvasElement, true),
};

/** Counts 0, 1, 2 and 3 across the pages, and the danger count beside the tickets. */
export const AllCounts: Story = {
  args: {
    links: links({ alarm: 2, inbox: 1, processes: 3, roles: 2, tasks: 3 }),
    main: { ...IDLE, asks: 2 },
  },
  play: async ({ canvasElement }) => expectOneRhythm(canvasElement, true),
};

/** The home current, with the main session working. */
export const HomeCurrent: Story = {
  args: {
    current: "/",
    links: links({ alarm: 0, inbox: 2, processes: 0, roles: 1, tasks: 1 }),
    main: { ...IDLE, state: "Working", tone: "working" },
  },
};

/** Another session's chat open: it sits under Tasks, which keeps its words and leaves the fill to the child. */
export const ChildCurrent: Story = {
  args: {
    child: "SquishyLeavitt",
    current: "/sessions/SquishyLeavitt",
    links: links({ alarm: 0, inbox: 1, processes: 0, roles: null, tasks: 2 }),
  },
};

export const CollapsedNoCounts: Story = {
  args: { open: false },
  play: async ({ canvasElement }) => expectOneRhythm(canvasElement, false),
};

/** Folded with counts everywhere: no number on any icon, the home's state dot alone; the counts are in the tooltips. */
export const CollapsedAllCounts: Story = {
  args: {
    links: links({ alarm: 2, inbox: 1, processes: 3, roles: 2, tasks: 3 }),
    main: { ...IDLE, asks: 2 },
    open: false,
  },
  play: async ({ canvasElement }) => expectOneRhythm(canvasElement, false),
};

/** Folded with another session's chat open: the item takes back the fill the child cannot show. */
export const CollapsedChildCurrent: Story = {
  args: {
    child: "SquishyLeavitt",
    current: "/sessions/SquishyLeavitt",
    links: links({ alarm: 0, inbox: 1, processes: 0, roles: null, tasks: 2 }),
    open: false,
  },
};

export const CollapsedHomeNotRunning: Story = {
  args: {
    current: "/",
    main: { ...IDLE, state: "Not running", tone: "down" },
    open: false,
  },
};
