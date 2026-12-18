import type { EndedPin } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { NOW, withPanel } from "../../../.storybook/app";
import { DonePins } from "./DonePins";

const [NOTE, , DOC] = snapshotOf(fixture).status?.pins ?? [];
if (NOTE === undefined || DOC === undefined) {
  throw new Error("the snapshot fixture pins no note and document");
}
const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();

/** One pin per way a pin ends: marked done (Undo while it would not have expired), its ticket or pull request closed, expired, replaced. */
const ENDED: readonly EndedPin[] = [
  { ...NOTE, done: ago(5), ended: "done", id: "D1", title: "Sign in to Slack again" },
  { ...NOTE, done: ago(35), ended: "ticket", id: "D2", title: "Freeze deploys until Friday" },
  {
    ...NOTE,
    done: ago(120),
    ended: "pr",
    id: "D3",
    title: "Don't merge #691 by hand",
    until: { kind: "pr", ref: "Les-Sherpas/overlord#687" },
  },
  {
    ...NOTE,
    done: ago(300),
    ended: "expired",
    expires: ago(300),
    id: "D4",
    title: "Answer the dentist",
  },
  { ...DOC, done: ago(600), ended: "replaced", id: "D5" },
];

const meta = {
  args: { now: NOW, pins: ENDED },
  component: DonePins,
  decorators: [
    withPanel,
    (Story) => (
      <div className="w-full max-w-3xl p-4">
        <Story />
      </div>
    ),
  ],
  title: "Organisms/Notes/DonePins",
} satisfies Meta<typeof DonePins>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Folded: the one line that says how many ended lately. */
export const Folded: Story = {};

/** Unfolded: each ended pin, why and when, Undo on the one marked done. */
export const Open: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /Done/u }));
    await expect(await within(canvasElement).findByText("Sign in to Slack again")).toBeVisible();
  },
};

/** The same in the dark. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };

/** Nothing ended lately: nothing is drawn. */
export const Nothing: Story = { args: { pins: [] } };
