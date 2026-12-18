import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, fn, userEvent, within } from "storybook/test";
import { ModelPicker } from "./ModelPicker";

const LISTED = [
  "anthropic/claude-opus-5",
  "anthropic/claude-sonnet-5",
  "mimic/claude-opus-5-5",
  "mimic/claude-sonnet-5-5",
  "mimic/claude-haiku-5-5",
];

const meta = {
  title: "Organisms/ModelPicker",
  component: ModelPicker,
  args: {
    attrs: { "aria-label": "Model", id: "story-model" },
    listed: LISTED,
    onPick: fn(),
    value: "mimic/claude-sonnet-5-5",
  },
  decorators: [(Story) => <div className="w-80">{Story()}</div>],
} satisfies Meta;

export default meta;
/** The props are a union (with or without a fallback), which Storybook cannot type args from: stories are untyped. */
type Story = StoryObj;

/** A model chosen: its name in the field. */
export const Chosen: Story = {};

/** Opened on the chosen model: every model listed, grouped by provider, the name over the id. */
export const Open: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("combobox", { name: "Model" }));
    await expect(await within(document.body).findAllByRole("option")).toHaveLength(LISTED.length);
  },
};

/** A search matches the name or the id. */
export const Searched: Story = {
  play: async ({ canvasElement }) => {
    const input = within(canvasElement).getByRole("combobox", { name: "Model" });
    await userEvent.clear(input);
    await userEvent.type(input, "haiku");
    await expect(await within(document.body).findAllByRole("option")).toHaveLength(1);
  },
};

/** Nothing chosen yet, the list still being read. */
export const Pending: Story = { args: { listed: undefined, pending: true, value: null } };

/** A stored id the list does not hold still reads, first. */
export const Unlisted: Story = { args: { value: "openrouter/some-model" } };

/** With a choice for no model of its own: "Same as the main session", picked like a model. */
function WithFallback() {
  const [value, setValue] = useState<string | null>(null);
  return (
    <ModelPicker
      attrs={{ "aria-label": "Model", id: "story-model-fallback" }}
      fallback="Same as the main session"
      listed={LISTED}
      onPick={setValue}
      value={value}
    />
  );
}

export const Fallback: Story = { render: () => <WithFallback /> };

/** Disabled while a write is saving. */
export const Disabled: Story = { args: { disabled: true } };
