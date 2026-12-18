import type { Meta, StoryObj } from "@storybook/react-vite";
import { BUSY, PROJECT } from "./fixtures";
import { ProcessCount } from "./ProcessCount";

const meta = {
  args: { project: PROJECT },
  component: ProcessCount,
  decorators: [
    (Story, { args }) =>
      args.variant === "sheet" ? (
        <div className="flex w-72 flex-col bg-sidebar p-2">
          <Story />
        </div>
      ) : (
        <div className="flex h-7 items-stretch border-t border-border bg-sidebar px-2 text-xs text-muted-foreground">
          <Story />
        </div>
      ),
  ],
  parameters: { api: { "GET /api/processes": BUSY } },
  title: "Molecules/Processes/ProcessCount",
} satisfies Meta<typeof ProcessCount>;

export default meta;
type Story = StoryObj<typeof meta>;

/** In the footer strip: the queue in a few words, a link to Processes. */
export const Strip: Story = {};

/** The same in the dark. */
export const StripDark: Story = { globals: { theme: "dark" } };

/** At the foot of a phone's rail sheet. */
export const Sheet: Story = { args: { variant: "sheet" } };

/** Nothing queued. */
export const Idle: Story = {
  parameters: { api: { "GET /api/processes": { ...BUSY, entries: [], held: null } } },
};

/** The queue off: nothing is drawn. */
export const Off: Story = {
  parameters: { api: { "GET /api/processes": { ...BUSY, enabled: false } } },
};
