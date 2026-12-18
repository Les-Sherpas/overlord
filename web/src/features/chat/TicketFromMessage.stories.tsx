import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { withDock } from "../../../.storybook/dock";
import { TicketFromMessageButton } from "./TicketFromMessage";

const TEXT = "Fold the guard into one pass.\n\nIt reads twice now: once for rules, once for paths.";

/** The button as a message draws it: hover-revealed, so the story forces the message group's hover state. */
function Message() {
  return (
    <div className="group/msg flex items-center gap-2 p-4">
      <span className="text-sm">{TEXT.split("\n")[0]}</span>
      <TicketFromMessageButton
        at={1_800_000_000_000}
        author="Ann"
        className="opacity-100"
        entryKey="assistant:7"
        session="Ann"
        text={TEXT}
      />
    </div>
  );
}

const meta = {
  component: Message,
  decorators: [withDock],
  parameters: {
    api: {
      "GET /api/approvals": { approvals: [] },
      "GET /api/node-approvals": { approvals: [] },
      "GET /api/snapshot": fixture,
    },
    dock: { folded: true },
    layout: "fullscreen",
  },
  title: "Features/Chat/TicketFromMessage",
} satisfies Meta<typeof Message>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The button at rest. */
export const Button: Story = {};

/** The dialog open: title prefilled from the message's first line, the message quoted. */
export const Open: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: "Spin off as ticket" }),
    );
    await expect(await within(document.body).findByRole("dialog")).toBeTruthy();
  },
};

/** The open dialog in the dark. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };
