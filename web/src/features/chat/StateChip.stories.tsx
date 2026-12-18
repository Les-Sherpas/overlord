import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, screen } from "storybook/test";
import { createPopoverHandle } from "@/components/atoms/Popover";
import { StateChip } from "./StateChip";

const TASK = snapshotOf(fixture).table.subjects[0] ?? null;

const meta = {
  args: {
    handle: createPopoverHandle<unknown>(),
    node: null,
    notLive: false,
    project: "/test/workspace",
    roleTitle: "Worker",
    state: { name: "Ann", reason: null, status: "working", task: TASK },
    vocab: {},
    waitsOnYou: false,
  },
  component: StateChip,
  title: "Molecules/Chat/StateChip",
} satisfies Meta<typeof StateChip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** At work: the state's badge; a tap explains it and links the task. */
export const Working: Story = {
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button"));
    await expect(await screen.findByRole("dialog")).toBeVisible();
  },
};

/** Idle. */
export const Idle: Story = {
  args: { state: { name: "Ann", reason: null, status: "idle", task: null } },
};

/** Its task stalled, with why. */
export const Stalled: Story = {
  args: {
    state: { name: "Ann", reason: "no turn started since 07:40", status: "stalled", task: TASK },
  },
};

/** Its process gone. */
export const Stopped: Story = {
  args: { state: { name: "Ann", reason: "its process exited", status: "stopped", task: null } },
};

/** A question of the session waits for the owner. */
export const WaitsOnYou: Story = { args: { waitsOnYou: true } };

/** The stream is down: a warn dot on a phone, the reason in the popover. */
export const NotLive: Story = { args: { notLive: true } };

/** On a node that went to sleep. */
export const OnANode: Story = {
  args: {
    node: {
      load_at: "2027-01-15T07:52:40Z",
      load_average: 1.87,
      name: "laptop-work",
      online: false,
      parked: "silent",
      parked_since: "2027-01-15T07:53:30Z",
    },
  },
};

/** The dark theme. */
export const WorkingDark: Story = { globals: { theme: "dark" } };
