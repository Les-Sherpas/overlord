import type { PinView } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { AnimatedList } from "@/components/atoms/AnimatedList";
import { NOW, withPanel } from "../../../.storybook/app";
import { withDock } from "../../../.storybook/dock";
import { LIST } from "./MarkDone";
import { NoteRow } from "./NoteRow";

const [NOTE] = snapshotOf(fixture).status?.pins ?? [];
if (NOTE === undefined) {
  throw new Error("the snapshot fixture pins nothing");
}
const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();

/** A note as the main session writes one: a title, bullets, a command, a link, what ends it. */
const FULL: PinView = {
  ...NOTE,
  cmd: "./scripts/deploy.sh --env production",
  created: ago(25),
  id: "BZ",
  level: "HIGH",
  links: ["https://github.com/acme/web/pull/593"],
  text: [
    "- **What:** the demo service moves to the new host once you say go.",
    "- **Why now:** the old host's certificate lapses on Friday.",
  ].join("\n"),
  title: "Demo service move: say go",
  until: { kind: "ticket", ref: "demo-move" },
};

const meta = {
  args: { now: NOW, pin: FULL },
  component: NoteRow,
  decorators: [
    withPanel,
    withDock,
    (Story) => (
      <AnimatedList as="ul" className={`${LIST} w-full max-w-3xl p-4`}>
        <Story />
      </AnimatedList>
    ),
  ],
  parameters: { layout: "fullscreen" },
  title: "Organisms/Notes/NoteRow",
} satisfies Meta<typeof NoteRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** High: the warn card and gauge, its ID, what ends it, Cite and the check; folded. */
export const High: Story = {};

/** Unfolded: the bullets, the command to copy, the link. */
export const Open: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByText("Demo service move: say go"));
    await expect(
      await within(canvasElement).findByText(/the old host's certificate/u),
    ).toBeVisible();
  },
};

/** The same in the dark. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };

/** Critical: the danger card. */
export const Critical: Story = { args: { pin: { ...FULL, level: "CRITICAL" } } };

/** No level and no body: the quiet card, the title alone, nothing to unfold. */
export const Plain: Story = {
  args: { pin: { ...NOTE, cmd: null, created: ago(300), links: [], text: "", until: null } },
};

/** Close to expiry: when it ends, in the warn tone. */
export const Expiring: Story = {
  args: { pin: { ...FULL, expires: new Date(NOW + 3 * 3_600_000).toISOString(), until: null } },
};

/** Just added: a ring a moment, so the eye finds it. */
export const Fresh: Story = { args: { pin: { ...FULL, created: ago(0) } } };

/** On a phone: the controls a finger's size. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
