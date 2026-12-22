import type { MainState } from "@overlord/core/shell/mainState";
import type { RailLink } from "@overlord/core/shell/useShell";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { SidebarRailPanel } from "./SidebarRailPanel";
import { TabBar } from "./TabBar";

const MAIN: MainState = { asks: 2, name: "Lead", state: "Working", tone: "working" };

const LINKS: readonly RailLink[] = [
  {
    alarm: 1,
    count: 3,
    label: "Tasks",
    tip: null,
    to: "/tasks",
    words: "3 running · 1 session needs attention",
  },
  { alarm: 0, count: 2, label: "Messages", tip: null, to: "/messages", words: null },
  { alarm: 0, count: 1, label: "Processes", tip: null, to: "/processes", words: null },
];

const meta = {
  component: TabBar,
  decorators: [
    (Story) => (
      <SidebarProvider className="min-h-0 flex-col justify-end">
        <Story />
      </SidebarProvider>
    ),
  ],
  args: {
    home: false,
    links: LINKS,
    main: MAIN,
    mainWord: "Lead",
    pathname: "/tasks",
    project: "/test/workspace",
    section: "/tasks",
    todosOn: true,
  },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
  parameters: { layout: "fullscreen" },
  title: "Organisms/Shell/TabBar",
} satisfies Meta<typeof TabBar>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The phone's tab bar on Tasks: the current tab carries the 2px primary line, the counts are square badges. */
export const OnTasks: Story = {};

/** A stopped session needs attention even when no task is running. More opens the rail on the same Tasks page. */
export const AttentionOnly: Story = {
  args: {
    links: [
      {
        alarm: 1,
        count: 0,
        label: "Tasks",
        tip: null,
        to: "/tasks",
        words: "1 session needs attention",
      },
      ...LINKS.slice(1),
    ],
  },
  parameters: { route: "/tasks?project=%2Ftest%2Fworkspace" },
  render: (args) => (
    <>
      <SidebarRailPanel
        child={null}
        links={args.links}
        main={args.main}
        mainWord={args.mainWord}
        onHome={args.home}
        pathname={args.pathname}
        project={args.project}
        section={args.section}
        vocab={{}}
        workspace="Test workspace"
      />
      <TabBar {...args} />
    </>
  ),
};

/** On the main session's chat: Lead is the current tab. */
export const OnChat: Story = { args: { home: true, pathname: "/", section: "/" } };

/** The dark theme. */
export const Dark: Story = {
  globals: { theme: "dark", viewport: { isRotated: false, value: "mobile1" } },
};
