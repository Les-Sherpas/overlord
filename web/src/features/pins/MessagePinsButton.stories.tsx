import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { NEVER_ANSWERED, NOW } from "../../../.storybook/app";
import { withDock } from "../../../.storybook/dock";
import { COST_LENS, MESSAGE_PINS } from "./fixtures";
import { MessagePinsButton } from "./MessagePinsButton";
import { PinMessageButton } from "./PinMessageButton";
import { PinnedLens } from "./PinnedLens";

function api(pins: unknown) {
  return {
    "GET /api/approvals": { approvals: [] },
    "GET /api/lenses/lens-cost-table": COST_LENS,
    "GET /api/message-pins": pins,
    "GET /api/node-approvals": { approvals: [] },
    "GET /api/snapshot": fixture,
  };
}

/** The button at the edge of a page head, as the shell draws it: a pin that carried a lens shows it live under its row. */
function Head() {
  return (
    <div className="flex h-[36rem] justify-end overflow-hidden p-4">
      <MessagePinsButton renderLens={(id, project) => <PinnedLens id={id} project={project} />} />
    </div>
  );
}

const meta = {
  component: Head,
  decorators: [withDock],
  parameters: { dock: { folded: true }, layout: "fullscreen" },
  title: "Organisms/Pins/MessagePinsButton",
} satisfies Meta<typeof Head>;

export default meta;
type Story = StoryObj<typeof meta>;

async function openList(canvasElement: HTMLElement) {
  await userEvent.click(await within(canvasElement).findByRole("button", { name: /pins?$/u }));
}

/** Nothing is pinned: nothing is drawn. */
export const Nothing: Story = { parameters: { api: api([]) } };

/** A pin still being saved cannot be unpinned and is not included in the header count. */
export const PinningAMessage: Story = {
  parameters: { api: { ...api([]), "POST /api/message-pins": NEVER_ANSWERED } },
  render: () => (
    <div className="space-y-4 p-4">
      <MessagePinsButton />
      <div className="group/msg flex items-center justify-between gap-2">
        <p>Yes: the numbering stays as it is.</p>
        <PinMessageButton
          at={NOW}
          author="Ann"
          entryKey="pinning-message"
          session="billing-v2"
          text="Yes: the numbering stays as it is."
        />
      </div>
    </div>
  ),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const pin = await canvas.findByRole("button", { name: "Pin this message" });
    await userEvent.hover(pin);
    await userEvent.click(pin);
    await expect(
      await canvas.findByRole("button", { name: "Pinning this message" }),
    ).toBeDisabled();
    await expect(canvas.queryByRole("button", { name: /pins?$/u })).not.toBeInTheDocument();
  },
};

/** Three pins: the count in the neutral outline button. */
export const WithPins: Story = { parameters: { api: api(MESSAGE_PINS) } };

/** The list open: the user's message, a reply, and a pin that carried a lens (drawn by the parent). */
export const Open: Story = {
  ...WithPins,
  play: async ({ canvasElement }) => {
    await openList(canvasElement);
    await expect(await within(document.body).findByRole("dialog", { name: "Pins" })).toBeTruthy();
  },
};

/** The open list in the dark. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };

/** The open list on a phone: a sheet from the bottom edge. */
export const OpenOnAPhone: Story = {
  ...Open,
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};
