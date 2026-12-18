import type { Meta, StoryObj } from "@storybook/react-vite";
import { LINKS_BY_SLUG } from "./fixtures";
import { TicketLinks } from "./TicketLinks";

const meta = {
  title: "Organisms/Sessions/TicketLinks",
  component: TicketLinks,
  args: { allMerged: false, links: LINKS_BY_SLUG["docs-sweep"] ?? [] },
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
} satisfies Meta<typeof TicketLinks>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Two repositories: one failed check with its step, one still running. */
export const Default: Story = {};

/** A pending branch with its slot ordered. */
export const Pending: Story = { args: { links: LINKS_BY_SLUG["cache-bust"] ?? [] } };

/** Every pull request merged: the line says so. */
export const AllMerged: Story = {
  args: { allMerged: true, links: LINKS_BY_SLUG["tidy-logs"] ?? [] },
};

/** None planned. */
export const None: Story = { args: { links: [] } };
