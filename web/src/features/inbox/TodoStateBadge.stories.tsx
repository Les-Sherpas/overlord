import { NO_VOCAB } from "@overlord/api/vocab";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { TodoStateBadge } from "./TodoStateBadge";

const STATES = ["new", "in_progress", "ask", "error", "delegating", "postponed", "done"] as const;

const meta = {
  args: { state: "new", vocab: NO_VOCAB },
  component: TodoStateBadge,
  title: "Molecules/Inbox/TodoStateBadge",
} satisfies Meta<typeof TodoStateBadge>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A plain state: its word in brackets, as a terminal's status column prints it. */
export const New: Story = {};

/** Every state: an ask in the info tone, an error in the destructive one, the rest plain. */
export const States: Story = {
  render: (args) => (
    <div className="flex flex-col items-start gap-2">
      {STATES.map((state) => (
        <TodoStateBadge key={state} state={state} vocab={args.vocab} />
      ))}
    </div>
  ),
};

/** The same in the dark. */
export const StatesDark: Story = { ...States, globals: { theme: "dark" } };
