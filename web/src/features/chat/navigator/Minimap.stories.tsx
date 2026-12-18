import type { LogLayout } from "@overlord/core/chat/navigator/layout";
import { outlineOfEntries, sampleEntries } from "@overlord/core/chat/navigator/sample";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { MINIMAP_MAX, Minimap } from "./Minimap";

const outline = outlineOfEntries(sampleEntries());
const ROW = 100;
const HEIGHT = outline.marks.length * ROW;

const LAYOUT: LogLayout = {
  boxes: new Map(outline.marks.map((m, i) => [m.key, { height: ROW - 20, top: i * ROW }])),
  gutter: 100,
  height: HEIGHT,
  view: 400,
};

const meta = {
  args: {
    current: 1,
    layout: LAYOUT,
    log: { current: null },
    marks: outline.marks,
    scrollTop: 0,
    sections: outline.sections,
    titles: outline.sections.map((s) => s.title),
    width: MINIMAP_MAX,
  },
  component: Minimap,
  decorators: [
    (Story) => (
      <div className="flex h-96">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Chat/Minimap",
} satisfies Meta<typeof Minimap>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The conversation's map, the box over what the log shows, at the top. */
export const Top: Story = {};

/** Halfway down, in the second section. */
export const Halfway: Story = { args: { scrollTop: (HEIGHT - 400) / 2 } };

/** The dark theme. */
export const TopDark: Story = { globals: { theme: "dark" } };
