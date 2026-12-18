import type { Meta, StoryObj } from "@storybook/react-vite";
import { KeyHints } from "./KeyHints";

const meta = {
  args: { tickets: "tasks" },
  component: KeyHints,
  decorators: [
    (Story) => (
      <div className="@container w-[min(52rem,95vw)] text-xs text-subtle-foreground">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Chat/KeyHints",
} satisfies Meta<typeof KeyHints>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Every key the idle line offers, where there is room for them all. */
export const Wide: Story = {};

/** A narrower line: the last keys leave first. */
export const Narrow: Story = {
  decorators: [
    (Story) => (
      <div className="w-96">
        <Story />
      </div>
    ),
  ],
};

/** The dark theme. */
export const WideDark: Story = { globals: { theme: "dark" } };
