import type { Meta, StoryObj } from "@storybook/react-vite";
import { AgentCounts } from "./AgentCounts";

const meta = {
  title: "Molecules/AgentCounts/AgentCounts",
  component: AgentCounts,
  args: { project: "/test/workspace" },
  decorators: [
    (Story) => <div className="flex h-9 items-stretch border-t bg-sidebar text-sm">{Story()}</div>,
  ],
  parameters: {
    api: { "GET /api/agent-counts": { agents: 2, sessions: 3, subagents: 4 } },
  },
} satisfies Meta<typeof AgentCounts>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The footer strip's cell: sessions, agents and subagents, each spelled out in its tooltip. */
export const Strip: Story = {};

/** At the foot of a phone's sheet: the whole line in words. */
export const Sheet: Story = {
  args: { variant: "sheet" },
  decorators: [(Story) => <div className="w-80">{Story()}</div>],
};

/** The subagents not known. */
export const Unknown: Story = {
  parameters: { api: { "GET /api/agent-counts": { agents: 3, sessions: 3, subagents: null } } },
};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
