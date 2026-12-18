import type { Meta, StoryObj } from "@storybook/react-vite";
import { useRef } from "react";
import { fn } from "storybook/test";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { SpinoffWindow } from "./SpinoffWindow";

const QUOTE = {
  excerpt: "The guard read the session before the cookie parser ran.",
  source: { at: Date.parse("2026-11-27T06:12:00.000Z"), author: "Ann", key: "assistant:1" },
};

/** The chat's frame the window is held inside, above the composer. */
function InFrame(props: Omit<Parameters<typeof SpinoffWindow>[0], "frame">) {
  const frame = useRef<HTMLDivElement>(null);
  return (
    <div className="reading relative h-[36rem] w-[min(56rem,95vw)] rounded-lg border" ref={frame}>
      <SpinoffWindow {...props} frame={frame} />
    </div>
  );
}

const meta = {
  args: {
    frame: { current: null },
    onClose: fn(),
    project: "/test/workspace",
    quote: QUOTE,
    session: "Ann",
  },
  component: SpinoffWindow,
  parameters: { api: { "POST /api/sessions/Ann/spinoff": NEVER_ANSWERED } },
  render: ({ frame: _, ...args }) => <InFrame {...args} />,
  title: "Organisms/Chat/SpinoffWindow",
} satisfies Meta<typeof SpinoffWindow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Opening: the fork on its way, the quote it opened on waiting in its box. */
export const Opening: Story = {};

/** The fork could not open: why, and Retry. */
export const OpenFailed: Story = {
  parameters: {
    api: {
      "POST /api/sessions/Ann/spinoff": { body: { error: "Ann is not running" }, status: 409 },
    },
  },
};

/** The dark theme. */
export const OpeningDark: Story = { globals: { theme: "dark" } };
