import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { settingRow } from "../../../../.storybook/settings";
import { VocabControl } from "./VocabControl";

const meta = {
  args: {
    disabled: false,
    landed: 0,
    reset: fn(),
    row: settingRow({
      control: { k: "text" },
      id: "vocab.ticket",
      label: "Ticket",
      section: "Vocabulary",
      tab: "panel",
      value: "story|stories",
    }),
    write: fn(),
  },
  component: VocabControl,
  title: "Features/Settings/VocabControl",
} satisfies Meta<typeof VocabControl>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The word set, singular and plural. */
export const Chosen: Story = {};

/** Nothing set: the default word applies. */
export const Unset: Story = { args: { row: { ...meta.args.row, value: null } } };
