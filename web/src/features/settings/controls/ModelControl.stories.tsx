import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";
import { settingRow } from "../../../../.storybook/settings";
import { ModelControl } from "./ModelControl";

const MODELS = {
  efforts: {
    "anthropic/claude-opus-5": ["auto", "off", "medium", "high"],
    "mimic/claude-opus-5-5": ["auto", "off", "medium", "high", "xhigh"],
    "mimic/claude-sonnet-5-5": ["auto", "off", "low", "high"],
    "mimic/claude-haiku-5-5": [],
  },
  models: [
    "anthropic/claude-opus-5",
    "mimic/claude-opus-5-5",
    "mimic/claude-sonnet-5-5",
    "mimic/claude-haiku-5-5",
  ],
  no_tool_choice: [],
};

const meta = {
  args: {
    disabled: false,
    landed: 0,
    reset: fn(),
    row: settingRow({
      control: { k: "model" },
      default: "mimic/claude-sonnet-5-5",
      id: "model.worker",
      label: "Worker model",
      section: "Models",
      value: "mimic/claude-opus-5-5:high",
    }),
    write: fn(),
  },
  component: ModelControl,
  decorators: [(Story) => <div className="w-80">{Story()}</div>],
  parameters: { api: { "GET /api/models": MODELS } },
  title: "Molecules/Settings/ModelControl",
} satisfies Meta<typeof ModelControl>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A listed model with its `:level`. */
export const Chosen: Story = {};

/** Nothing stored: the field shows the model it falls back to. */
export const Unset: Story = { args: { row: { ...meta.args.row, value: null } } };

/** The list open, grouped by provider. */
export const Open: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("combobox", { name: "Worker model" }));
    await expect(await within(document.body).findByRole("listbox")).toBeTruthy();
  },
};

/** A saved model removed from the catalog is visible, but cannot be selected again. */
export const Unlisted: Story = {
  args: { row: { ...meta.args.row, value: "openrouter/some-model:low" } },
};

/** A literal ID exists in the catalog but cannot be chosen on a row that needs tools. */
export const FilteredLiteral: Story = {
  args: {
    row: {
      ...meta.args.row,
      id: "watchers.model",
      label: "Watchers: model",
      value: "mimic/claude-opus-5-5:high",
    },
  },
  parameters: {
    api: {
      "GET /api/models": {
        ...MODELS,
        models: [...MODELS.models, "mimic/claude-opus-5-5:high"],
        no_tools: ["mimic/claude-opus-5-5:high"],
        thinking: MODELS.efforts,
      },
    },
  },
};

/** A write refused: its error under the field. */
export const Refused: Story = { args: { error: "the catalog does not hold that model" } };

/** No verb writes the row. */
export const Disabled: Story = { args: { disabled: true } };
