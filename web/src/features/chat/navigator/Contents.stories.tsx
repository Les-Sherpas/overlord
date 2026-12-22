import type { NavLine } from "@overlord/core/chat/navigator/entries";
import { outlineOfEntries, sampleEntries } from "@overlord/core/chat/navigator/sample";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent } from "storybook/test";
import { Contents } from "./Contents";

const outline = outlineOfEntries(sampleEntries());

const meta = {
  args: { current: 1, jump: fn(), lines: outline.lines, titles: new Map() },
  component: Contents,
  decorators: [
    (Story) => (
      <div className="h-96 w-72">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Chat/Contents",
} satisfies Meta<typeof Contents>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The table of contents: sections and their moments, each in its kind's colour and icon, the reader's section marked. */
export const Outline: Story = {};

/** Icons alone, for a narrow gutter: each line's title is its tooltip. */
export const Compact: Story = {
  args: { compact: true },
  decorators: [
    (Story) => (
      <div className="w-10">
        <Story />
      </div>
    ),
  ],
};

/** The dark theme. */
export const OutlineDark: Story = { globals: { theme: "dark" } };
