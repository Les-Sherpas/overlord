import type { Meta, StoryObj } from "@storybook/react-vite";
import { roleOf, SETTINGS_API } from "../fixtures";
import { RoleModel } from "./RoleModel";

const meta = {
  title: "Organisms/Settings/RoleModel",
  component: RoleModel,
  args: { project: "/test/workspace", role: roleOf("worker") },
  decorators: [(Story) => <div className="@container w-[min(52rem,95vw)]">{Story()}</div>],
  parameters: { api: SETTINGS_API },
} satisfies Meta<typeof RoleModel>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A role following the main session's model and effort. */
export const SameAsMain: Story = {};

/** A role with its own model and effort. */
export const OwnModel: Story = { args: { role: roleOf("orchestrator") } };

/** On a phone: the pickers under their names. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
