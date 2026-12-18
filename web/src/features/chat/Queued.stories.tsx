import { formatCited } from "@overlord/core/chat/cite";
import { sentOf } from "@overlord/core/chat/outbox";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { NOW } from "../../../.storybook/app";
import { Queued } from "./Queued";

/** What the agent holds for the running turn: steering it at its next step, and messages for after it. */
const meta = {
  args: {
    deliver: fn(),
    dismiss: fn(),
    listed: [],
    queue: { followUp: [], steering: ["Use the https remote instead."] },
    remove: fn(),
    resend: fn(),
    unsent: [],
  },
  component: Queued,
  decorators: [
    (Story) => (
      <div className="reading w-[min(48rem,90vw)]">
        <Story />
      </div>
    ),
  ],
  title: "Features/Chat/Queued",
} satisfies Meta<typeof Queued>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Steering: Story = {};

export const FollowUp: Story = {
  args: { queue: { followUp: ["And then rebase #588."], steering: [] } },
};

export const Both: Story = {
  args: {
    queue: {
      followUp: ["And then rebase #588.", "Tell me when it is live."],
      steering: ["Use the https remote instead."],
    },
  },
};

/** A queued inline-ask answer: it reads as its own words, after how many excerpts it cites. */
export const CitingFollowUp: Story = {
  args: {
    queue: {
      followUp: [
        formatCited(
          [
            {
              excerpt: "Shall I restart the lead now to load the new brief?",
              source: { at: NOW, author: "SquishyLeavitt", key: `assistant:${NOW}` },
            },
          ],
          "No",
        ),
      ],
      steering: [],
    },
  },
};

const PIXEL =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

/** A message of pictures alone, then one of words and a picture: the thumbnails show, with the count when several. */
export const WithImages: Story = {
  args: {
    listed: [
      sentOf(
        "a",
        {
          images: [
            { data: PIXEL, mimeType: "image/png", type: "image" },
            { data: PIXEL, mimeType: "image/png", type: "image" },
          ],
          message: "",
          streamingBehavior: "followUp",
        },
        0,
      ),
      sentOf(
        "b",
        {
          images: [{ data: PIXEL, mimeType: "image/png", type: "image" }],
          message: "And then rebase #588.",
          streamingBehavior: "followUp",
        },
        1,
      ),
    ],
    queue: { followUp: ["", "And then rebase #588."], steering: [] },
  },
};
