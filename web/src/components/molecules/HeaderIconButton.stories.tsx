import type { Meta, StoryObj } from "@storybook/react-vite";
import { BellIcon, OctagonAlertIcon, SlidersHorizontalIcon } from "lucide-react";
import { expect, userEvent } from "storybook/test";
import { HeaderIconButton } from "./HeaderIconButton";

const meta = {
  args: { icon: <SlidersHorizontalIcon aria-hidden="true" />, label: "View" },
  component: HeaderIconButton,
  decorators: [
    (Story) => (
      <div className="flex items-center gap-1 p-4">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/HeaderIconButton",
} satisfies Meta<typeof HeaderIconButton>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Quiet: a bordered box, the header control's square, the icon alone. */
export const Default: Story = {};

/** A control whose state differs from the page's default (an open popup, a held filter). */
export const Active: Story = { args: { active: true } };

/** With a count: the box widens, the number rolls, the warn tone by default. */
export const WithCount: Story = {
  args: { count: 3, icon: <BellIcon aria-hidden="true" />, label: "3 unread" },
};

/** Danger tone. */
export const Danger: Story = {
  args: {
    count: 5,
    icon: <OctagonAlertIcon aria-hidden="true" />,
    label: "5 blockers",
    tone: "danger",
  },
};

/** Info tone. */
export const Info: Story = {
  args: {
    count: 2,
    icon: <OctagonAlertIcon aria-hidden="true" />,
    label: "2 blockers",
    tone: "info",
  },
};

/** A count of zero draws the quiet button. */
export const ZeroCount: Story = { args: { count: 0 } };

export const Disabled: Story = { args: { disabled: true } };

/** Keyboard focus draws the ring. */
export const Focused: Story = {
  play: async ({ canvas }) => {
    await userEvent.tab();
    await expect(canvas.getByRole("button", { name: "View" })).toHaveFocus();
  },
};

/** Hover darkens the border and the fill. */
export const Hovered: Story = {
  play: async ({ canvas }) => {
    await userEvent.hover(canvas.getByRole("button", { name: "View" }));
  },
};
