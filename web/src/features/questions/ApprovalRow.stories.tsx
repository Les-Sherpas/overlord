import { approvalItem } from "@overlord/core/questions/useQuestionItems";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { withDock } from "../../../.storybook/dock";
import { ApprovalRow } from "./ApprovalRow";
import { MERGE } from "./fixtures";

const NOW = Date.now();
const COMMAND = `overlord ${MERGE.argv.join(" ")}`;

const meta = {
  args: {
    approveLabel: "Approve",
    asker: MERGE.requester,
    command: COMMAND,
    deciding: false,
    failure: null,
    item: approvalItem(
      { command: COMMAND, title: MERGE.verb, why: MERGE.why },
      { asker: MERGE.requester, now: NOW, ref: "a4", requested: MERGE.requested },
    ),
    now: NOW,
    onApprove: fn(),
    onDeny: fn(),
    requested: MERGE.requested,
  },
  component: ApprovalRow,
  decorators: [
    withPanel,
    withDock,
    (Story) => (
      <ul className="flex w-96 flex-col rounded-lg bg-popover text-sm ring-1 ring-foreground/10">
        <Story />
      </ul>
    ),
  ],
  title: "Organisms/Questions/ApprovalRow",
} satisfies Meta<typeof ApprovalRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A waiting approval: who asks, the exact call, Approve and Deny, Cite. */
export const Waiting: Story = {};

/** The same in the dark. */
export const WaitingDark: Story = { globals: { theme: "dark" } };

/** While the answer goes out: both buttons wait. */
export const Deciding: Story = { args: { deciding: true } };

/** The answer did not land: why, under the row. */
export const Failed: Story = { args: { failure: "overlordd answered 409: already decided" } };

/** A node approval, which can only be approved. */
export const NotDeniable: Story = {
  args: { approveLabel: "Approve on laptop-demo", deniable: false },
};
