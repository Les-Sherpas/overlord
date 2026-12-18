import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { FileLink } from "@/components/atoms/FileLink";

const file = {
  kind: "code",
  line: 42,
  path: "web/src/main.tsx",
  resolved: "/work/web/src/main.tsx",
  size: 1204,
} as const;

const meta = {
  title: "Atoms/FileLink",
  component: FileLink,
  args: { children: "web/src/main.tsx", code: false, file, open: fn() },
  render: (args) => (
    <p className="max-w-prose text-sm">
      The entry point is <FileLink {...args} /> and mounts the router.
    </p>
  ),
} satisfies Meta<typeof FileLink>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A path the session wrote, as the link that opens it in the side panel. */
export const Default: Story = {};

/** A path that was written as inline code keeps that look. */
export const Code: Story = { args: { code: true } };
