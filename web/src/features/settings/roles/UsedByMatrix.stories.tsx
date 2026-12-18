import { PARTS, ROLES } from "@overlord/api/testing/roles";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { UsedByMatrix } from "./UsedByMatrix";

const meta = {
  title: "Molecules/Settings/UsedByMatrix",
  component: UsedByMatrix,
  args: { onPart: fn(), onRole: fn(), parts: PARTS, roles: ROLES.roles },
  decorators: [(Story) => <div className="w-[min(52rem,95vw)]">{Story()}</div>],
} satisfies Meta<typeof UsedByMatrix>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Which role reads which shared part. */
export const Default: Story = {};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
