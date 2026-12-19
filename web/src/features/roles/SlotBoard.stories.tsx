import type { Meta, StoryObj } from "@storybook/react-vite";
import { carriage, SELF_REVIEW, slot } from "./fixtures";
import { SlotBoard } from "./SlotBoard";

const NOW = Date.parse("2027-01-15T08:00:00Z");

const SLOTS = [
  slot(452, {
    expires: "2027-01-15T08:20:00Z",
    position: 1,
    pr: 910,
    self_review: SELF_REVIEW,
    session: "Bob",
    state: "called",
  }),
  slot(453, {
    position: 2,
    pr: 912,
    size: "medium",
    waiting: "after #452: both touch crates/overlord/src/merge",
  }),
  slot(454, {
    eta_minutes: 12,
    pr: 913,
    session: "Cleo",
    state: "preparing",
    waiting: "its gate is not green yet",
  }),
  slot(455, {
    eta_minutes: 45,
    session: "Dan",
    size: "large",
    state: "ordered",
    waiting: "its pull request does not exist yet",
  }),
  slot(456, { base: "release-1.2", off_default: true, pr: 915 }),
  slot(457, {
    hold: "the release waits for #912",
    pr: 916,
    session: "Eve",
    state: "preparing",
    waiting: "held by its session: the release waits for #912",
  }),
  carriage(316, {}),
  carriage(317, {}),
];

const meta = {
  args: { autoMerge: "yes", change: null, now: NOW, slots: SLOTS },
  component: SlotBoard,
  decorators: [
    (Story) => (
      <div className="w-full max-w-4xl p-4">
        <Story />
      </div>
    ),
  ],
  parameters: { layout: "fullscreen" },
  title: "Molecules/Roles/SlotBoard",
} satisfies Meta<typeof SlotBoard>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One slot called, one ready behind it, one preparing, one ordered, one off the default base, one held, two on a train. */
export const Queue: Story = {};

/** The same in the dark. */
export const QueueDark: Story = { globals: { theme: "dark" } };

/** Auto merge off, the move from merge lanes not yet acknowledged: the line saying what changed. */
export const Changed: Story = {
  args: {
    autoMerge: "ask",
    change: "Merge lanes are gone: one queue per repository and base now calls the slots.",
  },
};

/** On a phone: each slot's facts under its number. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

/** No slot and nothing changed: nothing is drawn. */
export const Empty: Story = { args: { slots: [] } };
