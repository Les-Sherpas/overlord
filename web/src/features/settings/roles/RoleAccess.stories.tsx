import { roleSettings } from "@overlord/core/prompts/roles";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { roleOf, rolesGroup, SETTINGS_API } from "../fixtures";
import { RoleAccess } from "./RoleAccess";

/** Role `id`'s access rows, as its pane picks them from the Roles section. */
const rowsOf = (id: string) =>
  roleSettings(
    rolesGroup().parts.flatMap((p) => p.shown.map((s) => s.row)),
    roleOf(id).role,
  );

const meta = {
  title: "Organisms/Settings/RoleAccess",
  component: RoleAccess,
  args: {
    onSection: fn(),
    project: "/test/workspace",
    role: roleOf("worker"),
    rows: rowsOf("worker"),
  },
  decorators: [(Story) => <div className="w-[min(52rem,95vw)]">{Story()}</div>],
  parameters: { api: SETTINGS_API },
} satisfies Meta<typeof RoleAccess>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The worker's MCP servers, skills and verbs. */
export const Worker: Story = {};

/** The orchestrator's. */
export const Orchestrator: Story = {
  args: { role: roleOf("orchestrator"), rows: rowsOf("orchestrator") },
};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
