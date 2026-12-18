import type { MainState } from "@overlord/core/shell/mainState";
import type { RailLink } from "@overlord/core/shell/useShell";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { TabBar } from "./TabBar";

const MAIN: MainState = { asks: 2, name: "Lead", state: "Working", tone: "working" };

const LINKS: readonly RailLink[] = [
  { alarm: 1, count: 3, label: "Tasks", tip: null, to: "/tasks", words: null },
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

/** On the main session's chat: Lead is the current tab. */
export const OnChat: Story = { args: { home: true, pathname: "/", section: "/" } };

/** The dark theme. */
export const Dark: Story = {
  globals: { theme: "dark", viewport: { isRotated: false, value: "mobile1" } },
};
