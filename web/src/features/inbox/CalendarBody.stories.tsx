import { CREATE, followup, UPDATE } from "@overlord/api/testing/followups";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { Dialog, DialogContent } from "@/components/molecules/Dialog";
import { withPanel } from "../../../.storybook/app";
import { CalendarBody } from "./CalendarBody";

/** The change the update proposes, its event found by a scout. */
const FOUND = followup({
  ...UPDATE,
  current: {
    end: "2026-12-03T11:00:00+01:00",
    link: "https://calendar.google.com/event?eid=ev1",
    location: "Cabinet Dupont",
    start: "2026-12-03T10:00:00+01:00",
    title: "Dentist",
  },
  event_id: "ev1",
  id: 8,
  state: "ready",
});

const meta = {
  args: { followup: CREATE, onClose: fn() },
  component: CalendarBody,
  decorators: [
    withPanel,
    (Story) => (
      <Dialog open>
        <DialogContent className="sm:max-w-lg">
          <Story />
        </DialogContent>
      </Dialog>
    ),
  ],
  parameters: { docs: { story: { height: "32rem", inline: false } } },
  title: "Molecules/Inbox/CalendarBody",
} satisfies Meta<typeof CalendarBody>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Create: the new event and its calendar, Confirm. */
export const Create: Story = {};

/** The same in the dark. */
export const CreateDark: Story = { globals: { theme: "dark" } };

/** Update, the event found: each field as it is and as it will be. */
export const UpdateDiff: Story = { args: { followup: FOUND } };

/** Update before the event is found: overlord looks for it first. */
export const UpdateLooking: Story = { args: { followup: UPDATE } };
