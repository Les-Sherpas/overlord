import type { Meta, StoryObj } from "@storybook/react-vite";
import { LINKS_BY_SLUG, taskLink, withRuns } from "./fixtures";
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

/** Merged pull requests collapse to one “+N merged”, so the cell never grows with a pile of green rows. */
export const MergedCollapse: Story = {
  args: {
    links: [
      taskLink(31, "les-sherpas/overlord", { pr: 78, state: "merged" }),
      taskLink(32, "les-sherpas/api", { pr: 523, state: "merged" }),
    ],
  },
};

/** The link that needs the eye leads: the one whose checks failed is drawn before the passing one. */
export const FailureLeads: Story = {
  args: {
    links: [
      taskLink(41, "les-sherpas/overlord", {
        checks: withRuns({ fail: [], pass: 3, pending: 0 }),
        pr: 901,
        state: "open",
      }),
      taskLink(42, "les-sherpas/api", {
        checks: withRuns({
          fail: [{ log: null, name: "lint", step: "run", url: "https://example.test/1" }],
          pass: 2,
          pending: 0,
        }),
        pr: 913,
        slot: 86,
        slot_state: "ordered",
        state: "open",
      }),
    ],
  },
};

/** Many pull requests: the merged ones collapse, so the cell stays a short row rather than a ragged column. */
export const ManyPullRequests: Story = {
  args: {
    links: [
      taskLink(51, "les-sherpas/overlord", { pr: 101, state: "open" }),
      taskLink(52, "les-sherpas/overlord", { pr: 102, state: "open" }),
      taskLink(53, "les-sherpas/api", { pr: 201, state: "merged" }),
      taskLink(54, "les-sherpas/api", { pr: 202, state: "merged" }),
      taskLink(55, "les-sherpas/api", { pr: 203, state: "merged" }),
    ],
  },
};
