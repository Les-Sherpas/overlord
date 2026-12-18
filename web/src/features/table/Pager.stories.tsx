import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { Pager } from "./Pager";

const meta = {
  args: {
    noun: (n: number) => (n === 1 ? "todo" : "todos"),
    onPage: fn(),
    onSize: fn(),
    page: 2,
    size: 25,
    sizes: [25, 50, 100],
    total: 140,
  },
  component: Pager,
  title: "Molecules/Table/Pager",
} satisfies Meta<typeof Pager>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A middle page: both ways open. */
export const Middle: Story = {};

/** The first page: no way back. */
export const First: Story = { args: { page: 1 } };

/** The last page. */
export const Last: Story = { args: { page: 6 } };

/** The next page on its way. */
export const Loading: Story = { args: { loading: true } };

/** Everything on one page. */
export const OnePage: Story = { args: { page: 1, total: 12 } };

/** On a phone. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
