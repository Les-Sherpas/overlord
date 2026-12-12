import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { settingRow } from "../../../../.storybook/settings";
import { ChoiceControl } from "./ChoiceControl";

const meta = {
  args: {
    disabled: false,
    landed: 0,
    reset: null,
    row: settingRow({
      control: { k: "enum", values: ["squash", "merge", "rebase"] },
      id: "merge.method",
      label: "Merge method",
      value: "squash",
    }),
    write: fn(),
  },
  component: ChoiceControl,
  title: "Features/Settings/ChoiceControl",
} satisfies Meta<typeof ChoiceControl>;

export default meta;
type Story = StoryObj<typeof meta>;

/** An `enum` row: its values as they are. */
export const Enum: Story = {};

/** A `submenu` row: each option with its label and description. */
export const Submenu: Story = {
  args: {
    row: settingRow({
      control: {
        k: "submenu",
        options: [
          {
            description: "Every agent works in its own worktree",
            label: "Worktrees",
            value: "worktree",
          },
          { description: "One clone per ticket", label: "Clones", value: "clone" },
        ],
      },
      id: "agents.checkout",
      label: "Checkout",
      section: "Roles",
      tab: "sessions",
      value: "worktree",
    }),
  },
};
