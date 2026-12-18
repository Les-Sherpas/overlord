import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { ACTIVITIES, activityWord } from "@overlord/core/sessions/activity";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { ActivityDot, ActivityLabel } from "./ActivityDot";

const VOCAB = snapshotOf(fixture).vocab;

const meta = {
  args: { activity: "working", vocab: VOCAB },
  component: ActivityDot,
  title: "Molecules/Sessions/ActivityDot",
} satisfies Meta<typeof ActivityDot>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A session in a turn: green and pulsing (still under reduced motion). */
export const Working: Story = {};

/** Every activity, each with its word as the ticket's panel says it. */
export const All: Story = {
  render: (args) => (
    <ul className="flex flex-col gap-2">
      {ACTIVITIES.map((a) => (
        <li className="flex items-center gap-3 text-xs" key={a}>
          <ActivityDot {...args} activity={a} />
          <span>{activityWord(a, args.vocab)}</span>
        </li>
      ))}
    </ul>
  ),
};

/** The dot with its word, as the ticket panel's head draws it; a closed ticket reads Done with no dot. */
export const Label: Story = {
  render: (args) => (
    <div className="flex flex-col gap-2">
      <ActivityLabel activity="incident" incident="429 rate limited" vocab={args.vocab} />
      <ActivityLabel activity={null} vocab={args.vocab} />
    </div>
  ),
};
