import type { Meta, StoryObj } from "@storybook/react-vite";
import { TechnicalDetail } from "./TechnicalDetail";

const meta = {
  title: "Molecules/Setup/TechnicalDetail",
  component: TechnicalDetail,
  args: {
    text: "overlordd answered 500: could not write /Users/ann/.omp/models.yml: permission denied (os error 13)",
  },
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
} satisfies Meta<typeof TechnicalDetail>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The server's words, folded under "Technical detail". */
export const Default: Story = {};

/** A long path with no break point wraps anywhere. */
export const LongPath: Story = {
  args: { text: `ENOENT: /very/long/path/${"segment-".repeat(12)}end` },
};
