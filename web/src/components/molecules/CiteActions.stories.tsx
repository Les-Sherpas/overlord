import type { Meta, StoryObj } from "@storybook/react-vite";
import { GitForkIcon, TextQuoteIcon } from "lucide-react";
import { expect, fn } from "storybook/test";
import { CiteActions } from "./CiteActions";

const cite = { icon: TextQuoteIcon, label: "Cite", onPress: fn() };

const meta = {
  title: "Molecules/CiteActions",
  component: CiteActions,
  args: { actions: [cite], place: { left: 160, top: 56 } },
  decorators: [
    (Story) => (
      <div className="relative h-40 w-80 rounded-md border bg-card p-3 text-sm">
        <p>
          The guard read the session <mark>before the cookie parser ran</mark>, so a fresh cookie
          looked like no session.
        </p>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof CiteActions>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Cite under a selection. */
export const Cite: Story = {
  play: async ({ args, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Cite" }));
    await expect(args.actions[0]?.onPress).toHaveBeenCalledOnce();
  },
};

/** The chat's row on a desktop: Spin-off beside Cite. */
export const WithSpinoff: Story = {
  args: { actions: [cite, { icon: GitForkIcon, label: "Spin-off", onPress: fn() }] },
};

/** Over the selection, when the frame's foot leaves no room under it. */
export const Above: Story = { args: { place: { bottom: 92, left: 160 } } };

/** An artifact's offer when its session's chat is not open: the one wider button, kept inside the frame. */
export const OpenChatToCite: Story = {
  args: {
    actions: [{ icon: TextQuoteIcon, label: "Open Ann's chat to cite", onPress: fn() }],
    onCancel: fn(),
    place: { left: 152, top: 56 },
  },
};

/** The same in the dark. */
export const CiteDark: Story = { globals: { theme: "dark" } };
