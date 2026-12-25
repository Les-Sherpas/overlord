import type { CheckRun, LinkChecks } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { CiProgress } from "./CiProgress";

/** Epoch seconds a few minutes before the story opens, so elapsed times and estimates read as they would live. */
const NOW_S = Math.floor(Date.now() / 1000);

function run(name: string, state: CheckRun["state"], over: Partial<CheckRun> = {}): CheckRun {
  return {
    finished: state === "passed" || state === "failed" ? NOW_S - 60 : null,
    name,
    started: state === "queued" ? null : NOW_S - 280,
    state,
    usual: null,
    ...over,
  };
}

function checksOf(runs: CheckRun[]): LinkChecks {
  return {
    fail: [],
    head: "6df827f",
    ignored: 0,
    pass: runs.filter((r) => r.state === "passed").length,
    pending: runs.filter((r) => r.state === "running" || r.state === "queued").length,
    runs,
  };
}

const meta = {
  title: "Molecules/Sessions/CiProgress",
  component: CiProgress,
  args: { checks: checksOf([]), kind: "branch" },
} satisfies Meta<typeof CiProgress>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A fresh push: every check waits for a runner. Nothing sweeps yet, nothing is timed. */
export const Queued: Story = {
  args: {
    checks: checksOf([run("fmt", "queued"), run("lint", "queued"), run("rust", "queued")]),
  },
};

/**
 * Checks under way: two passed, two running (their segments sweep), one queued; the longest running one's time, and the
 * slowest timed job's time left (the queued one has no usual time, so it is left out).
 */
export const RunningMixed: Story = {
  args: {
    checks: checksOf([
      run("fmt", "passed"),
      run("lint", "passed"),
      run("rust", "running", { usual: 540 }),
      run("web", "running", { started: NOW_S - 95, usual: 300 }),
      run("macos", "queued"),
    ]),
  },
  play: async ({ canvasElement }) => {
    const element = within(canvasElement).getByRole("button", {
      name: /^branch CI · CI 2\/5 done ·/u,
    });
    await userEvent.tab();
    await expect(element).toHaveFocus();
  },
};

const ESTIMATED = {
  checks: checksOf([
    run("fmt", "passed"),
    run("lint", "passed"),
    run("rust", "running", { usual: 540 }),
    run("web", "running", { started: NOW_S - 95, usual: 300 }),
  ]),
  reason: "overlord #1077 · Merge called · #117",
};

/** Earlier runs tell each unfinished check's usual time: the time left is the slowest one's. */
export const RunningWithEstimate: Story = { args: ESTIMATED };

/** One check failed while another still runs: it settles red at once, static. */
export const OneFailed: Story = {
  args: {
    checks: checksOf([
      run("fmt", "passed"),
      run("lint", "failed"),
      run("rust", "running", { usual: 540 }),
      run("web", "passed"),
    ]),
  },
};

/** Every check passed: green and static. */
export const AllPassed: Story = {
  args: {
    checks: checksOf([
      run("fmt", "passed"),
      run("lint", "passed"),
      run("rust", "passed"),
      run("web", "passed"),
    ]),
  },
};

/** For a reader who asked for less motion: the same segments, count and times, with no sweep. */
export const ReducedMotion: Story = {
  args: { ...ESTIMATED, still: true },
};

/** Checks under way, in the dark. */
export const RunningDark: Story = {
  args: ESTIMATED,
  globals: { theme: "dark" },
};

/** The task cell's checks line: a short meter, the time left else the time elapsed, a failure by its check's name. */
export const Compact: Story = {
  render: () => (
    <div className="flex flex-col gap-2">
      <CiProgress {...ESTIMATED} compact kind="branch" />
      <CiProgress
        checks={checksOf([
          run("fmt", "passed"),
          run("lint", "failed"),
          run("rust", "passed"),
          run("web", "passed"),
        ])}
        compact
        kind="branch"
      />
      <CiProgress
        checks={checksOf([run("fmt", "passed"), run("rust", "running"), run("web", "queued")])}
        compact
        kind="branch"
      />
    </div>
  ),
};

/** The two CIs a task shows, told apart by their label and running tone: the branch's, and main's after the merge. */
export const Kinds: Story = {
  render: () => (
    <div className="flex flex-col gap-2">
      {(["branch", "main"] as const).map((kind) => (
        <CiProgress {...ESTIMATED} key={kind} kind={kind} />
      ))}
    </div>
  ),
};

