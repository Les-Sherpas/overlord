import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";
import { DEPLOY, KEY } from "@/features/questions/fixtures";
import { withPanel } from "../../../.storybook/app";
import { AskForm, DeclineAsk } from "./AskForm";

const meta = {
  args: { ask: { created: null, html: DEPLOY, id: 2, session: "Lead" } },
  component: AskForm,
  decorators: [
    withPanel,
    (Story) => (
      <div className="w-96 text-sm">
        <Story />
      </div>
    ),
  ],
  title: "Organisms/Asks/AskForm",
} satisfies Meta<typeof AskForm>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A form ask in its row: the session's prose, its controls, Send and Decline. */
export const Choice: Story = {};

/** The same in the dark. */
export const ChoiceDark: Story = { globals: { theme: "dark" } };

/** A required field left empty: Send says which, before anything goes out. */
export const Unanswered: Story = {
  args: { ask: { created: null, html: KEY, id: 3, session: "Lead" } },
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /Send/u }));
    await expect(within(canvasElement).getByRole("textbox")).toBeVisible();
  },
};

/** Decline asks first: the question and Keep the ask / Decline in place. */
export const DeclineAsking: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(
      within(canvasElement).getByRole("button", { name: /Decline to answer/u }),
    );
  },
  render: () => <DeclineAsk busy={false} declining={false} onDecline={fn()} session="Lead" />,
};
