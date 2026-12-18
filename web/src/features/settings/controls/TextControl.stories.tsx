import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { settingRow } from "../../../../.storybook/settings";
import { TextControl } from "./TextControl";

const meta = {
  args: {
    disabled: false,
    landed: 0,
    reset: fn(),
    row: settingRow({
      control: { k: "text" },
      default: "main",
      id: "merge.base",
      label: "Base branch",
      value: "main",
    }),
    write: fn(),
  },
  component: TextControl,
  title: "Molecules/Settings/TextControl",
} satisfies Meta<typeof TextControl>;

export default meta;
type Story = StoryObj<typeof meta>;

export const PlainText: Story = {};

/** A number with its floor: below it the field says so and Save waits. */
export const NumberField: Story = {
  args: {
    row: settingRow({
      control: { k: "number", min: 1 },
      id: "capacity.agents",
      label: "Agents",
      section: "Host",
      value: "6",
    }),
  },
};

/** A secret typed into a masked field, as the Mimic key row is (a sealed secret has `SecretControl`): never shown. */
export const Secret: Story = {
  args: {
    row: settingRow({
      control: { k: "text", mono: true, secret: true },
      id: "mimic.key",
      label: "Mimic key",
      secret: true,
      section: "Models",
      value: null,
    }),
  },
};

/** No verb writes the row: it only reads. */
export const ReadOnly: Story = {
  args: {
    row: (({ set: _, ...row }) => row)(
      settingRow({
        control: { k: "text" },
        id: "panel.url",
        label: "Panel URL",
        value: "http://localhost:7380",
      }),
    ),
  },
};
