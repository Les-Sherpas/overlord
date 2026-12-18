import type { Meta, StoryObj } from "@storybook/react-vite";
import { Tokens } from "@/components/atoms/Tokens";

const meta = {
  title: "Atoms/Tokens",
  component: Tokens,
  render: (args) => (
    <pre className="rounded-lg border bg-card p-3 font-mono text-sm">
      <code>
        <Tokens {...args} />
      </code>
    </pre>
  ),
} satisfies Meta<typeof Tokens>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One highlighted line: each token takes its `--hl-*` colour from the theme, and foreground text stays bare. */
export const Default: Story = {
  args: {
    line: [
      ["const", 4],
      [" greeting ", 0],
      ["=", 4],
      [" ", 0],
      ['"hello"', 2],
      [";", 0],
      [" // 42 greetings", 3],
    ],
  },
};
