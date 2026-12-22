import type { HistoryEntry } from "@overlord/api/history/api";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { Button } from "@/components/atoms/Button";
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
    (Story) => (
      <div className="flex h-[40rem] w-full max-w-[28rem] flex-col border bg-card">{Story()}</div>
    ),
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

/** A synthetic service with three separately requested pages. */
export const Paginated: Story = {
  args: { head: LONG_HISTORY.head },
  parameters: {
    api: {
      "GET /api/tickets/fix-login/history": (request: Request) => {
        const offset = Number(new URL(request.url).searchParams.get("before") ?? 0);
        const end = offset + 9;
        return Response.json({
          entries: LONG_HISTORY.entries.slice(offset, end).map((entry, index) => ({
            ...entry,
            id: LONG_HISTORY.head - offset - index,
          })),
          head: LONG_HISTORY.head,
          next_before: end < LONG_HISTORY.entries.length ? String(end) : null,
        });
      },
    },
  },
};

const LIVE_ROUTINE = [
  {
    at: "2027-01-15T08:03:00Z",
    id: 12,
    kind: "unblocked",
    text: "Build wait released.",
    tier: "routine",
  },
  {
    at: "2027-01-15T08:02:00Z",
    id: 11,
    kind: "merge_ticket",
    text: "Merge requested.",
    tier: "routine",
  },
  {
    at: "2027-01-15T08:01:00Z",
    id: 10,
    kind: "dispatched",
    text: "Build queued.",
    tier: "routine",
  },
] satisfies HistoryEntry[];

/** Opening the run and appending an event exercises the same refresh as a new snapshot. */
export const LiveRoutineRun: Story = {
  args: { head: 11 },
  parameters: {
    api: () => {
      let head = 11;
      return {
        "GET /api/tickets/fix-login/history": () => {
          const entries = [...LIVE_ROUTINE.filter((entry) => entry.id <= head), ...HISTORY.entries];
          const response = Response.json({ entries, head, next_before: null });
          head = 12;
          return response;
        },
      };
    },
  },
  render: function LiveRoutineStory(args) {
    const [head, setHead] = useState(args.head);
    return (
      <TicketHistory {...args} head={head}>
        {args.children}
        <Button onClick={() => setHead(12)} size="inline" variant="outline">
          Append routine event
        </Button>
      </TicketHistory>
    );
  },
};

/** No entry yet. */
export const Empty: Story = {
  args: { head: undefined },
  parameters: { api: { "GET /api/tickets/fix-login/history": NO_HISTORY } },
};

/** On a phone: one scroller, the History band sticks. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
