import type { Meta, StoryObj } from "@storybook/react-vite";
import { useRef, useState } from "react";
import { expect, fn, userEvent, within } from "storybook/test";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { SpinoffWindow } from "./SpinoffWindow";

const QUOTE = {
  excerpt: "The guard read the session before the cookie parser ran.",
  source: { at: Date.parse("2026-11-27T06:12:00.000Z"), author: "Ann", key: "assistant:1" },
};

/** The chat's frame the window is held inside, above the composer. */
function InFrame({ onClose, ...props }: Omit<Parameters<typeof SpinoffWindow>[0], "frame">) {
  const frame = useRef<HTMLDivElement>(null);
  const [opened, setOpened] = useState(true);
  return (
    <div className="reading relative h-[36rem] w-[min(56rem,95vw)] rounded-lg border" ref={frame}>
      {opened ? (
        <SpinoffWindow
          {...props}
          frame={frame}
          onClose={() => {
            setOpened(false);
            onClose();
          }}
        />
      ) : null}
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

/** A refused send leaves the quoted draft available to send again. */
export const PromptRefused: Story = {
  parameters: {
    api: {
      "DELETE /api/spinoffs/fixture-fork": NEVER_ANSWERED,
      "POST /api/sessions/Ann/spinoff": { id: "fixture-fork" },
      "POST /api/spinoffs/fixture-fork/prompt": {
        body: { error: "The copy did not accept the message" },
        status: 409,
      },
    },
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const draft = await canvas.findByRole("textbox", { name: "Message to the spin-off" });
    await expect(draft).toBeEnabled();
    await userEvent.type(draft, "What happened next?{Enter}");
    await canvas.findByText("The copy did not accept the message");
    await expect(draft).toHaveValue("What happened next?");
    await expect(canvas.getByText(QUOTE.excerpt)).toBeVisible();
    await expect(canvas.getByRole("button", { name: "Send" })).toBeEnabled();
  },
};

/** The dark theme. */
export const OpeningDark: Story = { globals: { theme: "dark" } };
