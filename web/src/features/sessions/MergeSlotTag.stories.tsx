import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { MergeSlotTag } from "./MergeSlotTag";

const meta = {
  title: "Molecules/Sessions/MergeSlotTag",
  component: MergeSlotTag,
  args: { number: "#912" },
} satisfies Meta<typeof MergeSlotTag>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A merge slot's number: an outline mono tag that says "slot", heard as "merge slot #912". */
export const Default: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByText("merge slot")).toBeTruthy();
  },
};

/** Beside a pull request's number, as the PR column draws them: the link is primary, the slot a tag. */
export const BesidePullRequest: Story = {
  render: (args) => (
    <span className="inline-flex items-center gap-x-1 font-mono text-muted-foreground text-xs">
      <span>overlord</span>
      <a className="text-primary tabular-nums" href="#pr">
        #913
      </a>
      <MergeSlotTag {...args} />
    </span>
  ),
};
