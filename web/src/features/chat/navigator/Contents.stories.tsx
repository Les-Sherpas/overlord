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

/** Even a single section of a thousand moments draws only the joins around the view. */
export const LongSection: Story = {
  args: {
    className: "h-full",
    current: 0,
    jump: fn(),
    lines: Array.from(
      { length: 1_000 },
      (_, i): NavLine => ({
        key: `line-${i}`,
        kind: i === 0 ? "user" : "done",
        level: i === 0 ? 0 : 1,
        ref: null,
        section: 0,
        title: i === 0 ? "A long conversation" : `Moment ${i}`,
      }),
    ),
  },
  play: async ({ args, canvas }) => {
    const list = canvas.getByRole("list");
    const start = canvas.getByRole("button", { current: "location" });
    start.focus();
    await userEvent.keyboard("{End}");
    const end = canvas.getByRole("button", { name: /Moment 999/u });
    await expect(end).toHaveFocus();
    const joins = list.parentElement?.querySelectorAll('[data-span="spine"] > span');
    await expect(joins?.length).toBeLessThan(40);
    await userEvent.keyboard("{Enter}");
    await expect(args.jump).toHaveBeenLastCalledWith("line-999");
    await userEvent.keyboard("{Home}");
    await expect(canvas.getByRole("button", { current: "location" })).toHaveFocus();
  },
};
