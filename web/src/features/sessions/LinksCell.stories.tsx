import type { Meta, StoryObj } from "@storybook/react-vite";
import { LINKS_BY_SLUG } from "./fixtures";
import { LinksCell } from "./LinksCell";

const meta = {
  title: "Molecules/Sessions/LinksCell",
  component: LinksCell,
  args: { links: LINKS_BY_SLUG["fix-login"] ?? [] },
  decorators: [(Story) => <div className="w-56">{Story()}</div>],
} satisfies Meta<typeof LinksCell>;

export default meta;
type Story = StoryObj<typeof meta>;

/** An open pull request whose checks passed, its slot called. */
export const Open: Story = {};

/** Two repositories at once: one CI failed, one running. */
export const TwoRepositories: Story = { args: { links: LINKS_BY_SLUG["docs-sweep"] ?? [] } };

/** A pending branch, its slot ordered, no pull request yet. */
export const Pending: Story = { args: { links: LINKS_BY_SLUG["cache-bust"] ?? [] } };

/** A merged pull request. */
export const Merged: Story = { args: { links: LINKS_BY_SLUG["tidy-logs"] ?? [] } };

/** No pull request planned: the muted dashed circle. */
export const None: Story = { args: { links: [] } };
