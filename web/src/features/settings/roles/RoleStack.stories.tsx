import { PARTS, ROLES } from "@overlord/api/testing/roles";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { roleOf, SETTINGS_API } from "../fixtures";
import { RoleStack } from "./RoleStack";

const meta = {
  title: "Organisms/Settings/RoleStack",
  component: RoleStack,
  args: {
    onFinal: fn(),
    onSharedPage: fn(),
    parts: PARTS,
    project: "/test/workspace",
    role: roleOf("worker"),
    roles: ROLES.roles,
  },
  decorators: [(Story) => <div className="w-[min(52rem,95vw)]">{Story()}</div>],
  parameters: { api: SETTINGS_API },
} satisfies Meta<typeof RoleStack>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The worker's prompt as a stack of parts, shared ones marked, each opening its editor. */
export const Worker: Story = {};

/** The main session's stack. */
export const MainSession: Story = { args: { role: roleOf("lead") } };

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
