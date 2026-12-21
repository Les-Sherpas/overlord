import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { BAND_ROW, NeedsBand } from "./NeedsBand";

const row = (key: string, who: string, what: string) => (
  <li className={BAND_ROW} key={key}>
    <Badge variant="warn">{key}</Badge>
    <span className="font-medium">{who}</span>
    <span className="min-w-0 flex-1 truncate">{what}</span>
    <Button size="dense" variant="outline">
      Open
    </Button>
  </li>
);

const meta = {
  title: "Molecules/NeedsBand",
  component: NeedsBand,
  args: {
    label: "Needs you",
    line: "Lead asks, Scout stopped",
    noun: "what needs you",
    rows: [
      row("ask", "Lead", "Which branch should the release come from?"),
      row("stopped", "Scout", "Stopped: its session crashed"),
      row("alert", "Merge", "CI is red on #588"),
    ],
  },
  parameters: { layout: "padded" },
} satisfies Meta<typeof NeedsBand>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Every row blocks the owner: at the desk all show. */
export const Default: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("heading", { name: "Needs you" })).toBeVisible();
  },
};

/** One row: nothing to fold. */
export const SingleRow: Story = {
  args: { rows: [row("ask", "Lead", "Which branch should the release come from?")] },
};

/** Starts folded on a phone, over a chat where the thread needs the room. */
export const Folded: Story = { args: { folded: true } };
