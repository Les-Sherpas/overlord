import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { ReadingSection } from "./ReadingSection";
import { resetReading, setReading, startReading } from "./reading";

/** The pane saves to this browser and draws on the page at once: each story starts from the defaults. */
const meta = {
  beforeEach: () => {
    startReading();
    resetReading();
    return resetReading;
  },
  component: ReadingSection,
  decorators: [
    (Story) => (
      <div className="w-[min(40rem,90vw)]">
        <Story />
      </div>
    ),
  ],
  title: "Organisms/Reading/ReadingSection",
} satisfies Meta<typeof ReadingSection>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Geist at 16 px, 36 em lines, normal spacing: nothing to reset. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    const pane = within(canvasElement);
    await expect(pane.getByRole("button", { name: "Reset to the defaults" })).toBeDisabled();
  },
};

/** A choice applies at once: the page's root carries it and the sample redraws. */
export const PickLarge: Story = {
  play: async ({ canvasElement }) => {
    const pane = within(canvasElement);
    await userEvent.click(pane.getByRole("radio", { name: /^L,/u }));
    await expect(document.documentElement.dataset.readingSize).toBe("l");
    await expect(pane.getByRole("button", { name: "Reset to the defaults" })).toBeEnabled();
  },
};

/** The low-vision reading: extra large Atkinson Hyperlegible, relaxed, narrow. */
export const LowVision: Story = {
  beforeEach: () =>
    setReading({ font: "atkinson", size: "xl", spacing: "relaxed", width: "narrow" }),
};

/** Shorter lines and paragraphs set close, with no blank line between them. */
export const Tight: Story = {
  beforeEach: () => setReading({ spacing: "tight" }),
};

/** The serif for long reading. */
export const Literata: Story = {
  beforeEach: () => setReading({ font: "literata" }),
};

/** The smallest text at the widest measure. */
export const SmallWide: Story = {
  beforeEach: () => setReading({ size: "s", width: "wide" }),
};

/** Wrapping code: the root carries it and the sample's long line wraps inside its block. */
export const WrapCode: Story = {
  play: async ({ canvasElement }) => {
    const pane = within(canvasElement);
    await userEvent.click(pane.getByRole("radio", { name: /^Wrap,/u }));
    await expect(document.documentElement.dataset.readingCode).toBe("wrap");
    const pre = canvasElement.querySelector("pre");
    if (pre === null) throw new Error("no code block");
    await expect(pre.scrollWidth).toBeLessThanOrEqual(pre.clientWidth);
  },
};
