import type { Meta, StoryObj } from "@storybook/react-vite";
import { ScrollArea, ScrollBar } from "@/components/ui/scroll-area";

const LINES = Array.from(
  { length: 40 },
  (_, i) => `12:00:${String(i).padStart(2, "0")} step ${i + 1} done`,
);

const COLUMNS = Array.from({ length: 12 }, (_, i) => `Column ${i + 1}`);

const meta = {
  title: "UI/ScrollArea",
  component: ScrollArea,
} satisfies Meta<typeof ScrollArea>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A fixed-height box for content of any length, such as a log, with a quiet scrollbar. */
export const Vertical: Story = {
  render: (args) => (
    <ScrollArea {...args} className="h-48 w-72 rounded-md border">
      <div className="p-3 font-mono text-xs">
        {LINES.map((line) => (
          <div key={line}>{line}</div>
        ))}
      </div>
    </ScrollArea>
  ),
};

/** A row wider than its box, scrolled sideways. */
export const Horizontal: Story = {
  render: (args) => (
    <ScrollArea {...args} className="w-72 rounded-md border">
      <div className="flex gap-3 p-3">
        {COLUMNS.map((column) => (
          <div className="w-24 shrink-0 rounded-md bg-muted p-2 text-xs" key={column}>
            {column}
          </div>
        ))}
      </div>
      <ScrollBar orientation="horizontal" />
    </ScrollArea>
  ),
};
