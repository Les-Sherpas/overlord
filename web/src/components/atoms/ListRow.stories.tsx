import type { Meta, StoryObj } from "@storybook/react-vite";
import { Badge } from "./Badge";
import { ListRow } from "./ListRow";

const meta = {
  title: "Atoms/ListRow",
  component: ListRow,
  args: { children: "Fix the login redirect", meta: "2h" },
  decorators: [
    (Story) => (
      <ul className="ov-list w-80">
        <Story />
      </ul>
    ),
  ],
} satisfies Meta<typeof ListRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A title and its facts. */
export const Default: Story = {};

/** A lead badge before the title, a long title cut to one line. */
export const WithLead: Story = {
  args: {
    children: "Port the queue to the new merge engine and keep every slot's verdict on a rebase",
    lead: <Badge variant="warn">review</Badge>,
  },
};

/** The same in the dark. */
export const Dark: Story = { ...WithLead, globals: { theme: "dark" } };
