import { NO_VOCAB } from "@overlord/api/vocab";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { InboxGlance } from "./InboxGlance";

const meta = {
  args: { glance: { asking: 2, failed: 1, needs: 7 }, vocab: NO_VOCAB },
  component: InboxGlance,
  decorators: [
    (Story) => (
      <div className="w-full max-w-3xl p-4">
        <Story />
      </div>
    ),
  ],
  parameters: { layout: "fullscreen" },
  title: "Molecules/Inbox/InboxGlance",
} satisfies Meta<typeof InboxGlance>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Seven need the owner: two ask them something, one failed. */
export const Needs: Story = {};

/** The same in the dark. */
export const NeedsDark: Story = { globals: { theme: "dark" } };

/** Nothing in a class: it draws nothing. */
export const NoneFailed: Story = { args: { glance: { asking: 2, failed: 0, needs: 3 } } };

/** Nothing needs the owner: said in neutral words. */
export const Nothing: Story = { args: { glance: { asking: 0, failed: 0, needs: 0 } } };

/** On a phone: a bare line, without its frame or the noun. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
