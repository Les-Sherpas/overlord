import type { Meta, StoryObj } from "@storybook/react-vite";
import { DownloadIcon, ExternalLinkIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { DockRow } from "./DockRow";

const meta = {
  title: "Atoms/DockRow",
  component: DockRow,
  args: {
    facts: <span>web/src/components/atoms/DockRow.tsx · 29 lines</span>,
    actions: (
      <>
        <Button aria-label="Open in the editor" size="icon-sm" variant="outline">
          <ExternalLinkIcon />
        </Button>
        <Button aria-label="Download" size="icon-sm" variant="outline">
          <DownloadIcon />
        </Button>
      </>
    ),
  },
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof DockRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A dock tab's second row: its facts on the left, its actions on the right. */
export const Default: Story = {};

/** A tab with no action: the facts take the row. */
export const FactsOnly: Story = { args: { actions: undefined } };

/** Long facts wrap on a phone rather than being cut, the row growing with them. */
export const LongFacts: Story = {
  args: {
    facts: (
      <span>
        merge-guard · 3 reviewers · last run 4 minutes ago · waiting on a reviewer to approve the
        exact head
      </span>
    ),
  },
};
