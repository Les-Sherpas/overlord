import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { settingRow } from "../../../../.storybook/settings";
import { SwitchControl } from "./SwitchControl";

const ROW = settingRow({
  control: { k: "switch" },
  id: "merge.auto",
  label: "Auto merge",
  value: "on",
});

const meta = {
  args: { disabled: false, landed: 0, reset: null, row: ROW, write: fn() },
  component: SwitchControl,
  title: "Molecules/Settings/SwitchControl",
} satisfies Meta<typeof SwitchControl>;

export default meta;
type Story = StoryObj<typeof meta>;

export const On: Story = {};

export const Off: Story = { args: { row: { ...ROW, value: "off" } } };

/** A write in flight: the switch waits for it. */
export const Disabled: Story = { args: { disabled: true } };
