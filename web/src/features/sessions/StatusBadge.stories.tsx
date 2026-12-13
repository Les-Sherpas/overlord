import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { SESSION_STATUSES, STATUSES } from "@overlord/core/sessions/status";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { StatusBadge } from "./StatusBadge";

const vocab = snapshotOf(fixture).vocab;

const meta = {
  title: "Features/Sessions/StatusBadge",
  component: StatusBadge,
  args: { status: "working", vocab },
  argTypes: {
    status: { control: "select", options: [...new Set([...STATUSES, ...SESSION_STATUSES])] },
    vocab: { table: { disable: true } },
  },
} satisfies Meta<typeof StatusBadge>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A session in a turn on its ticket: the pulsing dot. */
export const Working: Story = {};

/** An open ticket no session works yet. */
export const Open: Story = { args: { status: "open" } };

/** A closed ticket. */
export const Done: Story = { args: { status: "done" } };

/** Every ticket status, in the order the list pages rank them, then a session's idle. */
export const AllStatuses: Story = {
  render: (args) => (
    <div className="flex flex-wrap gap-2">
      {STATUSES.map((status) => (
        <StatusBadge key={status} status={status} vocab={args.vocab} />
      ))}
      <StatusBadge status="idle" vocab={args.vocab} />
    </div>
  ),
};

/** In a chat's header: under 375px the icon alone, its word kept for a screen reader; a tap explains it, so no tooltip. */
export const Narrow: Story = {
  args: { explained: true, narrow: true, status: "between" },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};
