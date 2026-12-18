import type { Meta, StoryObj } from "@storybook/react-vite";
import { ListTodoIcon } from "lucide-react";
import { fn } from "storybook/test";
import { NoRows } from "./NoRows";

const meta = {
  args: {
    empty: {
      description: "A session's task shows here.",
      icon: <ListTodoIcon />,
      title: "No tasks yet",
    },
    filterable: ["owner"],
    noun: (n: number) => (n === 1 ? "task" : "tasks"),
    onView: fn(),
    total: 0,
    view: { filters: {}, group: null, q: "", sort: [] },
  },
  component: NoRows,
  title: "Molecules/Table/NoRows",
} satisfies Meta<typeof NoRows>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Nothing in the list at all: its empty state. */
export const Empty: Story = {};

/** Rows exist, but the search hides every one: says so, with the way back. */
export const Searched: Story = {
  args: { total: 12, view: { filters: {}, group: null, q: "cache", sort: [] } },
};

/** Rows exist, but a filter hides every one. */
export const Filtered: Story = {
  args: { total: 12, view: { filters: { owner: ["Ann"] }, group: null, q: "", sort: [] } },
};
