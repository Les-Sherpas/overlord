import { REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { screenRegistry } from "@overlord/core/plugins/registry";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { withDock } from "../../../.storybook/dock";
import { PluginFrame } from "./PluginFrame";

const ENTRY = screenRegistry(REFERENCE_VIEW, []).resident[0];
if (ENTRY === undefined) {
  throw new Error("the reference view has a resident screen");
}

const FRAME = `POST /api/plugins/${encodeURIComponent(ENTRY.pluginId)}/frame`;

const meta = {
  title: "Organisms/Plugins/PluginFrame",
  component: PluginFrame,
  args: { screen: ENTRY },
  decorators: [withDock, (Story) => <div className="flex h-96 w-[28rem] border">{Story()}</div>],
  parameters: { api: { "GET /api/plugins": REFERENCE_VIEW, [FRAME]: NEVER_ANSWERED } },
} satisfies Meta<typeof PluginFrame>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Opening: the frame covered until the screen says it is ready. */
export const Opening: Story = {};

/** As a dashboard card. */
export const Card: Story = { args: { surface: "card" } };

/** overlordd refuses the frame: the failed state, with Reload and Details. */
export const Failed: Story = {
  parameters: {
    api: {
      "GET /api/plugins": REFERENCE_VIEW,
      [FRAME]: { body: { error: "the plugin's bundle is missing" }, status: 404 },
    },
  },
};
