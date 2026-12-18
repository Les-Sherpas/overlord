import type { Meta, StoryObj } from "@storybook/react-vite";
import { BotIcon, CpuIcon } from "lucide-react";
import { StripCell } from "@/components/atoms/StripCell";

const meta = {
  title: "Atoms/StripCell",
  component: StripCell,
  args: {
    children: <span className="truncate">2 running · 3 queued</span>,
    icon: CpuIcon,
    render: <button title="2 running · 3 queued" type="button" />,
  },
  argTypes: { icon: { control: false }, render: { control: false } },
} satisfies Meta<typeof StripCell>;

export default meta;
type Story = StoryObj<typeof meta>;

/** In the footer strip: its whole height, a hover fill, as the processing queue draws it. */
export const Strip: Story = {
  render: (args) => (
    <div className="flex h-7 items-stretch border-t border-border bg-sidebar px-2 text-xs text-muted-foreground">
      <StripCell {...args} />
      <StripCell
        icon={BotIcon}
        render={<button aria-label="3 sessions, 2 agents, 4 subagents" type="button" />}
      >
        <span aria-hidden="true">3 · 2 · 4</span>
      </StripCell>
    </div>
  ),
};

/** At the foot of a phone's rail sheet: a row a finger's height on the rail's fill. */
export const Sheet: Story = {
  args: { variant: "sheet" },
  render: (args) => (
    <div className="flex w-72 flex-col bg-sidebar p-2">
      <StripCell {...args} />
      <StripCell icon={BotIcon} variant="sheet">
        <span className="truncate">3 sessions · 2 agents · 4 subagents</span>
      </StripCell>
    </div>
  ),
};
