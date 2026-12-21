import type { Meta, StoryObj } from "@storybook/react-vite";
import { PlusIcon } from "lucide-react";
import { expect, screen, waitFor } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import {
  Tip,
  Tooltip,
  TooltipAt,
  TooltipContent,
  TooltipTrigger,
} from "@/components/atoms/Tooltip";

const meta = {
  component: Tooltip,
  title: "Atoms/Tooltip",
} satisfies Meta<typeof Tooltip>;

export default meta;
type Story = StoryObj<typeof meta>;

const PR_WORDS = "parole #23 merged · merge slot #971 merged · self-review: clean · CI 1 passed";

/** Opens the tooltip of the one button on the canvas and waits for it to show. */
const hoverAndShow: Story["play"] = async ({ canvas, userEvent }) => {
  await userEvent.hover(canvas.getByRole("button"));
  await waitFor(() => expect(screen.getByRole("tooltip")).toBeVisible());
};

/** The name of an icon-only control, shown on hover and on focus, in the popover's colours. */
export const Default: Story = {
  play: hoverAndShow,
  render: () => (
    <Tip text="Add a row">
      <Button aria-label="Add a row" size="control" iconOnly variant="outline">
        <PlusIcon />
      </Button>
    </Tip>
  ),
};

/** The same, in the dark theme. */
export const Dark: Story = { ...Default, globals: { theme: "dark" } };

/** A long sentence wraps inside the max width instead of running off the screen. */
export const Wrapping: Story = {
  play: hoverAndShow,
  render: () => (
    <Tip text={`${PR_WORDS}. ${PR_WORDS}`}>
      <Button variant="outline">PR chip</Button>
    </Tip>
  ),
};

/** The Tasks page's PR chip text, in the dark theme. */
export const WrappingDark: Story = { ...Wrapping, globals: { theme: "dark" } };

/** Placed beside the trigger when above would cover what the reader needs. */
export const Side: Story = {
  play: hoverAndShow,
  render: () => (
    <Tip side="right" text="Requests in the last 7 days">
      <Button variant="outline">Usage</Button>
    </Tip>
  ),
};

/** The parts, for a body `Tip` cannot express. */
export const Parts: Story = {
  play: hoverAndShow,
  render: () => (
    <Tooltip>
      <TooltipTrigger render={<Button variant="outline" />}>Parts</TooltipTrigger>
      <TooltipContent side="bottom">
        <b>Bold</b> and plain
      </TooltipContent>
    </Tooltip>
  ),
};

/** A label for a mark that is no element: drawn at a point of its frame, never past the frame's right edge. */
export const AtAPoint: Story = {
  render: () => (
    <div className="relative h-24 w-80 rounded-lg border bg-card">
      <TooltipAt at={{ left: 24, top: 64 }} id="tip">
        skill answer-minecraft: Minecraft or Create mod questions
      </TooltipAt>
    </div>
  ),
};

/** Near the frame's right edge. */
export const AtAPointNearTheEdge: Story = {
  globals: { theme: "dark" },
  render: () => (
    <div className="relative h-24 w-80 rounded-lg border bg-card">
      <TooltipAt at={{ left: 260, top: 64 }} id="tip">
        skill answer-minecraft: Minecraft or Create mod questions
      </TooltipAt>
    </div>
  ),
};

/** `slow`: a menu entry's explanation, a second after hover or focus. */
export const Slow: Story = {
  play: async ({ canvas, userEvent }) => {
    await userEvent.hover(canvas.getByRole("button"));
    await waitFor(() => expect(screen.getByRole("tooltip")).toBeVisible(), { timeout: 3000 });
  },
  render: () => (
    <Tip
      slow
      side="left"
      text="Give it to the main session, which works on it and tells you when it is done."
    >
      <Button variant="outline">Hand off</Button>
    </Tip>
  ),
};

/** `hidden`: kept closed. */
export const Hidden: Story = {
  render: () => (
    <Tip hidden text="Never shown">
      <Button variant="outline">Hidden</Button>
    </Tip>
  ),
};
