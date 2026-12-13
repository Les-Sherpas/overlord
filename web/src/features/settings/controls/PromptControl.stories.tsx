import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { settingRow } from "../../../../.storybook/settings";
import { PromptControl } from "./PromptControl";

const SHIPPED =
  "You are {{ W }}, an agent of workspace `{{ WORKSPACE }}`. The {{ t_lead }} is {{ LEAD }}.\n\nYour work comes only from the {{ t_lead }}, by message.";

const meta = {
  args: {
    disabled: false,
    landed: 0,
    reset: fn(),
    row: settingRow({
      control: { k: "prompt" },
      default: SHIPPED,
      id: "prompt.worker",
      label: "Agent brief",
      note: "The brief every agent starts with. A template: keep its required placeholders.",
      prompt: {
        defaultChanged: false,
        kind: "template",
        overridden: false,
        placeholders: [
          { name: "W", what: "the agent's name" },
          { name: "WORKSPACE", what: "the workspace's name, else its key" },
          { name: "LEAD", what: "the lead's name" },
        ],
        required: ["LEAD"],
        setTs: null,
        words: ["t_lead", "a_ticket"],
      },
      section: "Task prompts",
      tab: "sessions",
      value: SHIPPED,
    }),
    write: fn(),
  },
  component: PromptControl,
  title: "Features/Settings/PromptControl",
} satisfies Meta<typeof PromptControl>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The shipped default runs: Edit opens the text. */
export const ShippedDefault: Story = {};

/** An override runs; its editor offers Revert to default. */
export const Overridden: Story = {
  args: {
    row: { ...meta.args.row, changed: true, value: `${SHIPPED}\n\nAnswer in French.` },
  },
};

/** A plain-text prompt: no placeholders tab. */
export const PlainText: Story = {
  args: {
    row: settingRow({
      control: { k: "prompt" },
      default: "Write as the user: short, direct, no greeting.",
      id: "prompt.voice",
      label: "Voice",
      note: "How the user writes.",
      prompt: {
        defaultChanged: false,
        kind: "text",
        overridden: false,
        placeholders: [],
        required: [],
        setTs: null,
        words: [],
      },
      section: "Voice",
      tab: "sessions",
      value: "Write as the user: short, direct, no greeting.",
    }),
  },
};
