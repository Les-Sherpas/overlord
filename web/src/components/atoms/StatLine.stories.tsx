import type { Meta, StoryObj } from "@storybook/react-vite";
import { StatLine, StatValue } from "./StatLine";

const meta = {
  title: "Atoms/StatLine",
  component: StatLine,
  args: { count: 3, children: "open" },
} satisfies Meta<typeof StatLine>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The count in the ink, then its words. */
export const Default: Story = {};

/** A second figure inside the line. */
export const WithValue: Story = {
  args: {
    count: 12,
    children: (
      <>
        merged this week, <StatValue>4</StatValue> today
      </>
    ),
  },
};

/** No count: the card's empty state. */
export const Empty: Story = { args: { count: undefined, children: "Nothing open" } };

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
