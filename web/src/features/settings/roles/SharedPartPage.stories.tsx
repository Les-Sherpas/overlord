import { PARTS, ROLES } from "@overlord/api/testing/roles";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { SETTINGS_API } from "../fixtures";
import { SharedPartPage } from "./SharedPartPage";

/** Shared part `id` of the fixture. */
function partOf(id: string) {
  const found = PARTS.find((p) => p.id === id);
  if (found === undefined) {
    throw new Error(`no part ${id} in the fixture`);
  }
  return found;
}

const meta = {
  title: "Organisms/Settings/SharedPartPage",
  component: SharedPartPage,
  args: { onRole: fn(), part: partOf("common"), project: "/test/workspace", roles: ROLES.roles },
  decorators: [(Story) => <div className="w-[min(52rem,95vw)]">{Story()}</div>],
  parameters: { api: SETTINGS_API },
} satisfies Meta<typeof SharedPartPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A shared part on its own: who reads it, then its editor. */
export const Common: Story = {};

/** Another shared part. */
export const Voice: Story = { args: { part: partOf("voice") } };

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
