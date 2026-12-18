import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPanel } from "../../../.storybook/app";
import { HISTORY, LONG_HISTORY, NO_HISTORY } from "./fixtures";
import { TicketHistory } from "./TicketHistory";

/** The fixture's own clock, so every "ago" is stable. */
const NOW = 1_800_000_020_000;

const meta = {
  title: "Organisms/Sessions/TicketHistory",
  component: TicketHistory,
  args: {
    children: <h2 className="font-semibold text-lg">Fix the login redirect</h2>,
    head: HISTORY.head,
    now: NOW,
    slug: "fix-login",
  },
  decorators: [
    withPanel,
    (Story) => <div className="flex h-[40rem] w-[28rem] flex-col border bg-card">{Story()}</div>,
  ],
  parameters: { api: { "GET /api/tickets/fix-login/history": HISTORY } },
} satisfies Meta<typeof TicketHistory>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Milestones and summary revisions, newest first, the pinned facts above. */
export const Default: Story = {};

/** Four days of history: the list scrolls back to its start. */
export const Long: Story = {
  args: { head: LONG_HISTORY.head },
  parameters: { api: { "GET /api/tickets/fix-login/history": LONG_HISTORY } },
};

/** No entry yet. */
export const Empty: Story = {
  args: { head: undefined },
  parameters: { api: { "GET /api/tickets/fix-login/history": NO_HISTORY } },
};

/** On a phone: one scroller, the History band sticks. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
