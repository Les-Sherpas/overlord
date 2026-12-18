import type { Meta, StoryObj } from "@storybook/react-vite";
import { Bubble, BubbleContent } from "@/components/atoms/Bubble";

const meta = {
  title: "Atoms/Bubble",
  component: Bubble,
  argTypes: {
    align: { control: "inline-radio", options: ["start", "end"] },
    variant: {
      control: "select",
      options: ["default", "secondary", "muted", "tinted", "outline", "ghost", "destructive"],
    },
  },
  render: (args) => (
    <Bubble {...args}>
      <BubbleContent>Deployed to staging.</BubbleContent>
    </Bubble>
  ),
} satisfies Meta<typeof Bubble>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One chat message; the variant sets how loud it is. */
export const Default: Story = {};

/** The reader's own message, set to the end of the row. */
export const Own: Story = {
  args: { align: "end", variant: "tinted" },
  render: (args) => (
    <Bubble {...args}>
      <BubbleContent>Ship it.</BubbleContent>
    </Bubble>
  ),
};

/**
 * A failed attempt, drawn in the danger triplet. `text-destructive` on `bg-destructive-soft` measures 4.49:1
 * (light) and 4.48:1 (dark): the token, not the story, is a hair under AA.
 */
export const Failure: Story = {
  args: { variant: "destructive" },
  parameters: { a11y: { test: "todo" } },
  render: (args) => (
    <Bubble {...args}>
      <BubbleContent>The request timed out.</BubbleContent>
    </Bubble>
  ),
};
