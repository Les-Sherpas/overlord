import type { BlockerJson } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPanel } from "../../../.storybook/app";
import { BlockerRow } from "./BlockerRow";
import { BLOCKERS, LOCAL_JOBS_WAIT, TICKET_CLOSED_WAIT } from "./fixtures";

const KIND = (kind: string): BlockerJson => {
  const blocker = BLOCKERS.find((b) => b.kind === kind);
  if (blocker === undefined) {
    throw new Error(`the blockers fixtures hold no ${kind}`);
  }
  return blocker;
};

const meta = {
  args: { blocker: KIND("wait-task"), now: Date.now() },
  component: BlockerRow,
  decorators: [
    withPanel,
    (Story) => (
      <div className="flex w-[600px] max-w-full flex-col rounded-lg bg-card px-4 py-3 text-sm ring-1 ring-foreground/10">
        <Story />
      </div>
    ),
  ],
  title: "Organisms/Blockers/BlockerRow",
} satisfies Meta<typeof BlockerRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A task waiting on another: the kind chip, the holder, the age, the sentence, the ID and what clears it, on one line. */
export const WaitTask: Story = {};

/** A wait whose probe cannot run: the amber line down the row's edge. */
export const WaitProbeBroken: Story = { args: { blocker: KIND("wait") } };

/** A wait on another ticket closing, through the catalog's ticket-closed probe. */
export const WaitTicketClosed: Story = { args: { blocker: TICKET_CLOSED_WAIT } };

/** The same in the dark. */
export const WaitTicketClosedDark: Story = { ...WaitTicketClosed, globals: { theme: "dark" } };

/** A wait on the session's own sub-agents and background jobs: the detail stays in the reader. */
export const WaitOnOwnJobs: Story = { args: { blocker: LOCAL_JOBS_WAIT } };

export const SlackReply: Story = {
  parameters: { layout: "padded" },
  args: {
    blocker: {
      ...LOCAL_JOBS_WAIT,
      name: "wait-slack-reply",
      clears: { kind: "slack-reply", ref: null },
      target: null,
      detail: "Watching live Slack events.",
      prose: "Waits for a Slack reply from USENDER in TEXAMPLE/CEXAMPLE",
    },
  },
};

/** A refusing rule: the warn chip. */
export const Rule: Story = { args: { blocker: KIND("rule") } };

/** A park nothing watches: a long sentence cut at two lines. */
export const Parked: Story = { args: { blocker: KIND("parked") } };

/** A broken agent: the red line. */
export const Broken: Story = { args: { blocker: KIND("broken-agent") } };

/** The same in the dark. */
export const BrokenDark: Story = { ...Broken, globals: { theme: "dark" } };
