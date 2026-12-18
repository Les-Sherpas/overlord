import type { BlockerJson } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPanel } from "../../../.storybook/app";
import { BlockerRow } from "./BlockerRow";
import { BLOCKERS, LOCAL_JOBS_WAIT } from "./fixtures";

const KIND = (kind: string): BlockerJson => {
  const blocker = BLOCKERS.find((b) => b.kind === kind);
  if (blocker === undefined) {
    throw new Error(`the blockers fixtures hold no ${kind}`);
  }
  return blocker;
};

const meta = {
  args: { blocker: KIND("wait-task"), main: "Leda", now: Date.now(), project: "/test/workspace" },
  component: BlockerRow,
  decorators: [
    withPanel,
    (Story) => (
      <ul className="flex w-96 flex-col rounded-lg bg-popover text-sm ring-1 ring-foreground/10">
        <Story />
      </ul>
    ),
  ],
  title: "Organisms/Blockers/BlockerRow",
} satisfies Meta<typeof BlockerRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A task waiting on another: its link, no Clear. */
export const WaitTask: Story = {};

/** A wait with its probe. */
export const Wait: Story = { args: { blocker: KIND("wait") } };

/** A wait on the session's own sub-agents and background jobs: each sub-agent in the detail. */
export const WaitOnOwnJobs: Story = { args: { blocker: LOCAL_JOBS_WAIT } };

/** A refusing rule: its refused call in mono, the warn tone. */
export const Rule: Story = { args: { blocker: KIND("rule") } };

/** A park until a time. */
export const Parked: Story = { args: { blocker: KIND("parked") } };

/** A broken agent: the red bar, the ladder having told the user. */
export const Broken: Story = { args: { blocker: KIND("broken-agent") } };

/** The same in the dark. */
export const BrokenDark: Story = { ...Broken, globals: { theme: "dark" } };
