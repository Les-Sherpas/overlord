import { CREATE, DECISION } from "@overlord/api/testing/followups";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, screen, waitFor } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { FollowupDialog } from "./FollowupDialog";
import { TODO } from "./fixtures";

const DRAFTED = {
  followup: { ...DECISION, answer: "yes", draft: "Yes, I'll look at #4650 this afternoon." },
  target: { channel: "slack", msg_id: "C1/1700.1", recipient: "Bob Chen" },
};

const meta = {
  args: {
    onClose: fn(),
    opening: { answer: "yes", id: DECISION.id },
    todo: { ...TODO, followups: [DECISION, CREATE] },
  },
  component: FollowupDialog,
  decorators: [withPanel],
  parameters: {
    api: { [`POST /api/followups/${DECISION.id}/draft`]: DRAFTED },
    docs: { story: { height: "36rem", inline: false } },
  },
  play: async () => {
    await waitFor(() => expect(screen.getByRole("dialog")).toBeVisible());
  },
  title: "Organisms/Inbox/FollowupDialog",
} satisfies Meta<typeof FollowupDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

/** An answer: drafted in the user's voice, to check and send. */
export const Answer: Story = {};

/** The same in the dark. */
export const AnswerDark: Story = { globals: { theme: "dark" } };

/** A calendar change: the event, then Confirm. */
export const Calendar: Story = { args: { opening: { id: CREATE.id } } };

/** On a phone: the dialog takes the screen. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
