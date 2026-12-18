import type { Meta, StoryObj } from "@storybook/react-vite";
import { SplitBar } from "./SplitBar";

const meta = {
  title: "Atoms/SplitBar",
  component: SplitBar,
  args: {
    parts: [
      { count: 6, label: "open", tone: "info" },
      { count: 3, label: "waiting", tone: "warn" },
      { count: 1, label: "failed", tone: "destructive" },
      { count: 9, label: "merged", tone: "ok" },
    ],
  },
  decorators: [
    (Story) => (
      <div className="w-72">
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SplitBar>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Each part as wide as its count, in its tone. */
export const Default: Story = {};

/** Every tone the kit draws a part in. */
export const EveryTone: Story = {
  args: {
    parts: [
      { count: 1, label: "ok", tone: "ok" },
      { count: 1, label: "warn", tone: "warn" },
      { count: 1, label: "info", tone: "info" },
      { count: 1, label: "destructive", tone: "destructive" },
      { count: 1, label: "primary", tone: "primary" },
      { count: 1, label: "subtle", tone: "subtle" },
    ],
  },
};

/** Nothing counted: the empty track. */
export const Empty: Story = { args: { parts: [{ count: 0, label: "open", tone: "info" }] } };

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
