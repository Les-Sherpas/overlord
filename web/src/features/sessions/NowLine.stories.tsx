import type { Meta, StoryObj } from "@storybook/react-vite";
import { NowLine } from "./NowLine";

const meta = {
  title: "Molecules/Sessions/NowLine",
  component: NowLine,
  args: {
    held: false,
    summary: "Route and handler read; the guard test is written, `just test` runs.",
  },
  decorators: [(Story) => <div className="w-[min(24rem,calc(100vw-2rem))]">{Story()}</div>],
} satisfies Meta<typeof NowLine>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A short summary on one line. */
export const Short: Story = {};

/** A long summary cut to two lines, the toggle opening the whole of it. */
export const Long: Story = {
  args: {
    summary:
      "Cutover prep done earlier; C1 PRs handled (#157 merged, #593 rebased and force-pushed). #593's merge call was briefly re-called then revoked, and the orchestrator clarified the base moved. Waiting for the call, then rebase, gate and merge.",
  },
};

/** A held state: dimmed, nothing updates it. */
export const Held: Story = { args: { held: true } };
