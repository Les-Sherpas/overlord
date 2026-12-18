import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPanel } from "../../../.storybook/app";
import { BlockersList } from "./BlockersList";
import { BLOCKERS } from "./fixtures";

const meta = {
  args: { blockers: BLOCKERS, main: "Leda", now: Date.now(), project: "/test/workspace" },
  component: BlockersList,
  decorators: [
    withPanel,
    (Story) => (
      <div className="flex max-h-[32rem] w-96 flex-col overflow-y-auto rounded-lg bg-popover text-sm ring-1 ring-foreground/10">
        <Story />
      </div>
    ),
  ],
  title: "Organisms/Blockers/BlockersList",
} satisfies Meta<typeof BlockersList>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One row per card and link, oldest first. */
export const Every: Story = {};

/** The same in the dark. */
export const EveryDark: Story = { globals: { theme: "dark" } };
