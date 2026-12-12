import { GOLDEN } from "@overlord/core/testing/fixtures/mimic-parts";
import type { Status } from "@overlord/core/usage/mimic-status";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { UsageLine } from "./UsageLine";

/** Mimic's own cases, each with the status its `mimic-status.ts` was run on (the vendored copy's golden file). */
const CASES = GOLDEN.cases;
const AT = GOLDEN.now;

function statusOf(name: string): Status | null {
  const found = CASES.find((c) => c.name === name);
  if (found === undefined) {
    throw new Error(`no golden case ${name}`);
  }
  return found.status;
}

/** One case of the line, at the instant the golden file was taken. */
const meta = {
  args: { now: AT, status: statusOf("over pace") },
  component: UsageLine,
  title: "Features/Usage/UsageLine",
} satisfies Meta<typeof UsageLine>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Mimic: Story = {};

export const Stale: Story = { args: { status: statusOf("stale") } };

export const Learning: Story = { args: { status: statusOf("learning") } };

export const Lockout: Story = { args: { status: statusOf("model lockout") } };

export const Locked: Story = { args: { status: statusOf("locked, fallback ready") } };

export const Spent: Story = { args: { status: statusOf("spent") } };

/** Every case of Mimic's golden file, named, as a reviewer compares them. */
export const AllCases: Story = {
  render: ({ now }) => (
    <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2 text-[0.8125rem]">
      {CASES.map((c) => (
        <div className="contents" key={c.name}>
          <dt className="text-muted-foreground">{c.name}</dt>
          <dd>
            <UsageLine now={now} status={c.status} />
          </dd>
        </div>
      ))}
    </dl>
  ),
};
