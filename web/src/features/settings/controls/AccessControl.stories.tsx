import type { RoleAccess } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { settingRow } from "../../../../.storybook/settings";
import { AccessControl } from "./AccessControl";

const ROLE_ACCESS: RoleAccess = {
  servers: ["exa", "hindsight", "slack"],
  serversOff: ["slack"],
  sessions: [],
  skills: ["feature", "research", "lint-fix"],
  skillsOff: [],
  verbs: [],
  verbsError: null,
};

const meta = {
  args: {
    disabled: false,
    kind: "mcp",
    landed: 0,
    project: "/perso/workspace",
    reset: fn(),
    row: settingRow({
      applies: "restart",
      control: { k: "access", kind: "mcp" },
      id: "sessions.mcp.worker",
      label: "MCP servers of the sessions",
      section: "Roles",
      value: "exa,hindsight",
    }),
    write: fn(),
  },
  component: AccessControl,
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
  parameters: { api: { "GET /api/role-access": ROLE_ACCESS } },
  title: "Molecules/Settings/AccessControl",
} satisfies Meta<typeof AccessControl>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The allowed MCP servers as chips, the rest to pick. */
export const Servers: Story = {};

/** Nothing allowed. */
export const NoneAllowed: Story = { args: { row: { ...meta.args.row, value: "" } } };

/** The skills a role may use. */
export const Skills: Story = {
  args: {
    kind: "skills",
    row: settingRow({
      control: { k: "access", kind: "skills" },
      id: "sessions.skills.worker",
      label: "Skills of the sessions",
      section: "Roles",
      value: "feature,research",
    }),
  },
};

/** No verb writes the row. */
export const Disabled: Story = { args: { disabled: true } };
