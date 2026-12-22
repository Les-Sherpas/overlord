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
  decorators: [(Story) => <div className="w-full max-w-[52rem]">{Story()}</div>],
  parameters: { api: SETTINGS_API },
} satisfies Meta<typeof RoleAccess>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The worker's MCP servers, skills and verbs. */
export const Worker: Story = {};

/** The worker can use a catalog family, except an explicitly excluded member. */
export const MixedFilter: Story = {
  args: {
    rows: rowsOf("worker").map((shown) =>
      shown.row.id === "sessions.mcp.worker"
        ? { ...shown, row: { ...shown.row, value: "fruit-*,-fruit-pear" } }
        : shown,
    ),
  },
  parameters: {
    api: {
      ...SETTINGS_API,
      "GET /api/role-access": {
        ...SETTINGS_API["GET /api/role-access"],
        servers: ["fruit-apple", "fruit-pear", "vegetable-carrot"],
        serversOff: [],
      },
    },
  },
};

/** The orchestrator's. */
export const Orchestrator: Story = {
  args: { role: roleOf("orchestrator"), rows: rowsOf("orchestrator") },
};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
