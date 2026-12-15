import type { UserApproval } from "@overlord/api/client/types.gen";
import { userApprovalCardView } from "@overlord/core/approvals/approvals";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { UserApprovalCardView } from "./UserApprovalCard";

const PENDING: UserApproval = {
  argv: [
    "merge",
    "admin",
    "ask",
    "--repo",
    "Les-Sherpas/overlord",
    "--pr",
    "142",
    "--session",
    "Wren",
  ],
  decided: null,
  id: 7,
  requested: "2026-12-15T08:59:00Z",
  requester: "FizzyMeitner",
  requester_kind: "session",
  state: "pending",
  verb: "merge admin ask",
  why: "an admin merge past the base branch policy is the user's yes",
  workspace: "/perso/overlord",
};

/** A verb acting for the user that the main session or a token asked to run, in its chat, over the composer. */
const meta = {
  args: {
    card: userApprovalCardView(PENDING),
    deciding: false,
    failure: null,
    onApprove: fn(),
    onDeny: fn(),
  },
  component: UserApprovalCardView,
  decorators: [
    (Story) => (
      <div className="reading w-[min(48rem,90vw)]">
        <Story />
      </div>
    ),
  ],
  title: "Features/Chat/UserApprovalCard",
} satisfies Meta<typeof UserApprovalCardView>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Waiting: Story = {};

export const Sending: Story = { args: { deciding: true } };

export const FromAClientToken: Story = {
  args: {
    card: userApprovalCardView({
      ...PENDING,
      argv: ["config", "set", "--id", "guard.push", "--value", "off"],
      requester: "the user",
      requester_kind: "user",
      verb: "config set",
      why: "this setting decides the guard, the merge ladder, what sessions run with, or where data and code come from",
    }),
  },
};

export const NotDelivered: Story = {
  args: { failure: "approval #7 is denied, no longer waiting for an answer" },
};

export const Approved: Story = {
  args: {
    card: userApprovalCardView({ ...PENDING, decided: "2026-12-15T09:00:00Z", state: "approved" }),
  },
};
