import type { Allowlist } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { settingRow } from "../../../../.storybook/settings";
import { AllowlistControl } from "./AllowlistControl";

const LIST: Allowlist = {
  available: [
    { id: "c2", label: "Family" },
    { id: "c3", label: "Climbing club" },
  ],
  error: null,
  selected: [{ id: "c1", label: "Work group" }],
};

const meta = {
  args: {
    disabled: false,
    landed: 0,
    reset: fn(),
    row: settingRow({
      control: { k: "allowlist", source: "whatsapp" },
      id: "scout.whatsapp",
      label: "WhatsApp allowlist",
      note: "The chats its scout reads.",
      section: "Integrations",
      value: "1 chats",
    }),
    source: "whatsapp",
    write: fn(),
  },
  component: AllowlistControl,
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
  parameters: { api: { "GET /api/settings/allowlists/whatsapp": LIST } },
  title: "Molecules/Settings/AllowlistControl",
} satisfies Meta<typeof AllowlistControl>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One chat listed, two more to pick. */
export const Listed: Story = {};

/** Nothing listed yet. */
export const Empty: Story = {
  parameters: {
    api: { "GET /api/settings/allowlists/whatsapp": { ...LIST, selected: [] } },
  },
};

/** The store could not be read: what is listed stays, the reason under it. */
export const StoreError: Story = {
  parameters: {
    api: {
      "GET /api/settings/allowlists/whatsapp": {
        ...LIST,
        available: [],
        error: "the WhatsApp bridge does not answer",
      },
    },
  },
};
