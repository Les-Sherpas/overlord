import { COMMITMENT, DECISION } from "@overlord/api/testing/followups";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { Dialog, DialogContent } from "@/components/molecules/Dialog";
import { withPanel } from "../../../.storybook/app";
import { AnswerBody } from "./AnswerBody";

const DRAFTED = {
  followup: { ...DECISION, answer: "yes", draft: "Yes, I'll look at #4650 this afternoon." },
  target: { channel: "slack", msg_id: "C1/1700.1", recipient: "Bob Chen" },
};

const meta = {
  args: { answer: "yes", followup: DECISION, onClose: fn() },
  component: AnswerBody,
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
  parameters: {
    api: { [`POST /api/followups/${DECISION.id}/draft`]: DRAFTED },
    docs: { story: { height: "32rem", inline: false } },
  },
  title: "Molecules/Inbox/AnswerBody",
} satisfies Meta<typeof AnswerBody>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Yes drafted: to whom and where it goes, the draft to edit, Send. */
export const Drafted: Story = {};

/** The same in the dark. */
export const DraftedDark: Story = { globals: { theme: "dark" } };

/** A refusal: why first, in the user's words. */
export const RefuseReason: Story = { args: { answer: "no", followup: COMMITMENT } };
