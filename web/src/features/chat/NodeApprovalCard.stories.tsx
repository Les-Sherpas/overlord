import type { NodeApproval } from "@overlord/api/client/types.gen";
import { cardView } from "@overlord/core/node/approval";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { NodeApprovalCardView } from "./NodeApprovalCard";

const PENDING: NodeApproval = {
  command: '/bin/bash -c "$(curl -fsSL https://brew.example/install.sh)"',
  command_sha256: "3f2a9c41d7e05b6a8c1f4e2d9b7a6c5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a",
  decided: null,
  node: "nd_7f3a0c1e9b2d4a6f8e0c2b4d6f8a0c1e",
  node_name: "laptop-demo",
  request: "ap_01JF7Q8M2X3Y4Z5A6B7C8D9E0F",
  requested: "2026-12-13T08:59:00Z",
  run_sent: false,
  script_sha256: "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90",
  session: "Wren",
  state: "pending",
  why: "Homebrew is not installed on this laptop; the task needs `brew install jq`.",
};

/** A machine change a session on a node asks for, in its chat, over the composer. */
const meta = {
  args: {
    card: cardView(PENDING),
    deciding: false,
    failure: null,
    onApprove: fn(),
    onDeny: fn(),
  },
  component: NodeApprovalCardView,
  decorators: [
    (Story) => (
      <div className="reading w-[min(48rem,90vw)]">
        <Story />
      </div>
    ),
  ],
  title: "Features/Chat/NodeApprovalCard",
} satisfies Meta<typeof NodeApprovalCardView>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Waiting: Story = {};

export const Sending: Story = { args: { deciding: true } };

/** A run was sent but its send did not come back: it may have run, so only Approve again (it runs at most once). */
export const RunSentUnconfirmed: Story = {
  args: { card: cardView({ ...PENDING, run_sent: true }) },
};

export const NotDelivered: Story = {
  args: { failure: "node_unavailable: node laptop-demo: not connected" },
};

export const Approved: Story = {
  args: { card: cardView({ ...PENDING, decided: "2026-12-13T09:00:00Z", state: "approved" }) },
};

export const Denied: Story = {
  args: { card: cardView({ ...PENDING, decided: "2026-12-13T09:00:00Z", state: "denied" }) },
};

export const RefusedByTheNode: Story = {
  args: { card: cardView({ ...PENDING, decided: "2026-12-13T09:00:00Z", state: "refused" }) },
};

/** It ran, and the owner cancelled its password prompt on the node. */
export const PasswordCancelled: Story = {
  args: { card: cardView({ ...PENDING, decided: "2026-12-13T09:00:00Z", state: "cancelled" }) },
};

/** No script: a plain command, its digest the only one. */
export const PlainCommand: Story = {
  args: {
    card: cardView({
      ...PENDING,
      command: "sudo softwareupdate --install --all",
      script_sha256: null,
      why: "macOS reports two security updates waiting.",
    }),
  },
};
