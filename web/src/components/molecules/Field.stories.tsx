import type { Meta, StoryObj } from "@storybook/react-vite";
import { Input } from "@/components/atoms/Input";
import { Textarea } from "@/components/atoms/Textarea";
import { Field } from "./Field";

const meta = {
  title: "Molecules/Field",
  component: Field,
  args: {
    children: (attrs) => <Input {...attrs} defaultValue="perso" />,
    hint: "Picked for you. You can change it now or later in Settings.",
    label: "Name",
  },
  decorators: [(Story) => <div className="w-80 text-sm">{Story()}</div>],
} satisfies Meta<typeof Field>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A required field with its hint. */
export const WithHint: Story = {};

/** Refused: the error under the hint, both read with the control. */
export const WithError: Story = { args: { error: "A name holds letters, digits and dashes." } };

/** Optional, no hint. */
export const Optional: Story = { args: { hint: null, label: "Working directory", optional: true } };

/** A required field that shows its star, as an ask's form marks them. */
export const Marked: Story = { args: { hint: null, label: "Note", marked: true } };

/** A control that takes no input: its label muted. */
export const Disabled: Story = {
  args: {
    children: (attrs) => <Input {...attrs} defaultValue="perso" disabled={true} />,
    disabled: true,
  },
};

/** A multi-line control. */
export const Multiline: Story = {
  args: {
    children: (attrs) => <Textarea {...attrs} className="min-h-24 font-mono text-xs" />,
    hint: "What the role is asked to do each time it runs.",
    label: "Prompt",
  },
};
