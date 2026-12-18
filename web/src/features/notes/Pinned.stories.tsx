import type { PinView } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";
import { NOW, withPanel } from "../../../.storybook/app";
import { withDock } from "../../../.storybook/dock";
import { Pinned } from "./Pinned";

const PINS: readonly PinView[] = snapshotOf(fixture).status?.pins ?? [];
const NOTES = PINS.filter((pin) => pin.kind === "note");

const meta = {
  args: { now: NOW, onFile: fn(), pins: PINS },
  component: Pinned,
  decorators: [
    withPanel,
    withDock,
    (Story) => (
      <div className="flex w-full max-w-3xl flex-col gap-2 p-4">
        <Story />
      </div>
    ),
  ],
  parameters: { layout: "fullscreen" },
  title: "Organisms/Notes/Pinned",
} satisfies Meta<typeof Pinned>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Notes and a document: the Show toggle over them, the most urgent first. */
export const Mixed: Story = {};

/** The same in the dark. */
export const MixedDark: Story = { globals: { theme: "dark" } };

/** Documents only, picked with the toggle. */
export const DocumentsOnly: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /^Documents/u }));
    await expect(within(canvasElement).queryByText("Freeze deploys until Friday")).toBeNull();
  },
};

/** Notes alone: no toggle, nothing to pick between. */
export const NotesOnly: Story = { args: { pins: NOTES } };
