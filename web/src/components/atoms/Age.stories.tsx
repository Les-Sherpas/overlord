import type { Meta, StoryObj } from "@storybook/react-vite";
import { Age } from "@/components/atoms/Age";

const NOW = Date.parse("2027-01-15T12:00:00Z");

const meta = {
  title: "Atoms/Age",
  component: Age,
  args: { at: "2027-01-15T09:00:00Z", now: NOW, verb: "asked" },
  render: (args) => (
    <p className="flex items-center gap-2 text-xs text-muted-foreground">
      worker-3 <Age {...args} />
    </p>
  ),
} satisfies Meta<typeof Age>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A few hours old: quiet, in the surrounding colour. */
export const Recent: Story = {};

/** Past a day, a question that waited too long: warn and semibold. */
export const Stale: Story = { args: { at: "2027-01-13T12:00:00Z", stale: true } };

/** A caller's own wording: past a week, a todo's age reads as its day. */
export const Worded: Story = { args: { label: "30 Oct" } };

/** No instant known: nothing is drawn. */
export const Unknown: Story = { args: { at: null } };
