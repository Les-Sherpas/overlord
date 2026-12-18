import type { Meta, StoryObj } from "@storybook/react-vite";
import { KindIcon, Legend } from "./kinds";

const meta = {
  args: { kind: "ask" },
  component: KindIcon,
  title: "Molecules/Chat/kinds",
} satisfies Meta<typeof KindIcon>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One kind's icon in its colour. */
export const Icon: Story = {};

/** The legend of every kind: what the navigator's colours mean. */
export const KindLegend: Story = { render: () => <Legend /> };

/** The dark theme. */
export const KindLegendDark: Story = { globals: { theme: "dark" }, render: () => <Legend /> };
