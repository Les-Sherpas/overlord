import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { BulkTodoActions } from "./BulkTodoActions";
import { TODOS } from "./fixtures";

const meta = {
  args: { all: null, clear: fn(), motion: undefined, todos: TODOS },
  component: BulkTodoActions,
  decorators: [
    withPanel,
    (Story) => (
      <div className="flex w-full max-w-4xl flex-wrap items-center gap-2 p-4">
        <Story />
      </div>
    ),
  ],
  parameters: { layout: "fullscreen" },
  title: "Organisms/Inbox/BulkTodoActions",
} satisfies Meta<typeof BulkTodoActions>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Two todos chosen: the groups, then Priority and State. */
export const Desk: Story = {};

/** The same in the dark. */
export const DeskDark: Story = { globals: { theme: "dark" } };

/** On a phone: Done and Postpone, the rest in More. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
