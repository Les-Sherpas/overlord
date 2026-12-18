import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { Section } from "./Section";

const meta = {
  title: "Molecules/Section",
  component: Section,
  args: {
    title: "Questions",
    children: <p className="text-sm">Which branch should the release come from?</p>,
  },
  parameters: { layout: "padded" },
} satisfies Meta<typeof Section>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A heading with a `#` marker, then its rows. */
export const Default: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("region", { name: "Questions" })).toBeVisible();
  },
};

/** A count after the heading and a control on the section as a whole. */
export const WithCountAndAction: Story = {
  args: {
    count: 3,
    action: (
      <Button size="sm" variant="ghost">
        Dismiss all
      </Button>
    ),
  },
};

/** The one section that is the owner's own queue, set on the primary's quiet fill. */
export const Accent: Story = { args: { tone: "accent", count: 2 } };
