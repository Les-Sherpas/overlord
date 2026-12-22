import type { Meta, StoryObj } from "@storybook/react-vite";
import { createRef, useState } from "react";
import { expect, fn } from "storybook/test";
import { ModelChip } from "./ModelChip";

const SESSION = "Ann";

const meta = {
  args: {
    composer: createRef<HTMLTextAreaElement>(),
    disabled: false,
    live: "claude-sonnet-4-5",
    onClose: fn(),
    onOpen: fn(),
    open: false,
    project: "/test/workspace",
    query: "",
    served: { mode: "chosen", served: null },
    session: SESSION,
    setQuery: fn(),
    thinking: "medium",
  },
  component: ModelChip,
  decorators: [
    (Story) => (
      <div className="@container flex h-96 w-[min(40rem,90vw)] items-end">
        <Story />
      </div>
    ),
  ],
  parameters: {
    api: {
      [`GET /api/sessions/${SESSION}/models`]: {
        recent: 1,
        rows: [
          {
            current: true,
            id: "claude-sonnet-4-5",
            name: "Sonnet 4.5",
            provider: "anthropic",
            thinking: ["off", "low", "medium", "high"],
            thinkingLevel: "medium",
          },
          {
            id: "claude-opus-4-1",
            name: "Opus 4.1",
            provider: "anthropic",
            roles: [{ role: "plan", label: "plan" }],
            thinking: ["low", "medium", "high", "xhigh"],
            thinkingLevel: "medium",
          },
          {
            id: "auto",
            name: "Auto",
            provider: "mimic",
            roles: [{ role: "smol", label: "smol", auto: true }],
          },
          {
            id: "gpt-6.2-sol",
            name: "GPT-6.2 Sol",
            overContext: true,
            provider: "openai-codex",
            thinking: ["auto", "off", "low", "medium", "high", "xhigh", "max"],
            thinkingLevel: "high",
          },
          {
            id: "gpt-6.3-astra",
            name: "GPT-6.3 Astra",
            provider: "openai-codex",
            thinking: ["auto", "off", "low", "medium", "high", "xhigh", "max", "persistent"],
            thinkingLevel: "high",
          },
        ],
        total: 5,
      },
    },
  },
  title: "Organisms/Chat/ModelChip",
} satisfies Meta<typeof ModelChip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The session's own model and thinking level. */
export const Chosen: Story = {};

/** A 320px composer column; chat-room.ts also checks this story with a coarse pointer. */
export const Narrow: Story = {
  render: function NarrowPicker(args) {
    const [open, setOpen] = useState(false);
    return (
      <div className="@container w-80">
        <ModelChip
          {...args}
          open={open}
          onClose={() => setOpen(false)}
          onOpen={() => setOpen(true)}
        />
      </div>
    );
  },
  play: async ({ canvas }) => {
    const trigger = await canvas.findByRole("button", { name: /Change model and thinking/u });
    await expect(trigger.querySelector("svg.lucide-cpu")).toBeVisible();
  },
};

/** Open: the search, the models (Recent first) and the thinking levels. */
export const Open: Story = { args: { open: true } };

/** Mimic's auto router, before it served a request: the accent fill and the selector. */
export const AutoUnserved: Story = {
  args: { live: "mimic/auto", served: { mode: "auto", served: null } },
};

/** Mimic's auto router after a request: what served it, at what effort. */
export const AutoServed: Story = {
  args: {
    live: "mimic/auto",
    served: { mode: "auto", served: { effort: "high", model: "opus-4-1", provider: null } },
  },
};

/** A fallback provider answered the last request: the info fill. */
export const Fallback: Story = {
  args: {
    live: "mimic/auto",
    served: { mode: "fallback", served: { effort: null, model: "gpt-5", provider: "OpenAI" } },
  },
};

/** Nothing to switch while the session cannot take it. */
export const Disabled: Story = { args: { disabled: true } };

/** The dark theme. */
export const ChosenDark: Story = { globals: { theme: "dark" } };
