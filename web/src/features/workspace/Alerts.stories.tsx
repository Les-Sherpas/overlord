import { stoppedRemedy, stoppedWhy } from "@overlord/core/workspace/alerts";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ComponentProps, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { withPanel } from "../../../.storybook/app";
import { Alerts } from "./Alerts";

type Alert = ComponentProps<typeof Alerts>["alerts"][number];

const STOPPED: Alert = {
  clears: "Gus runs again",
  since: null,
  sessions: ["Gus"],
  tasks: { Gus: "Fix the login redirect" },
  detail: null,
  keys: ["pane:Gus"],
  remedy: {
    message: "Gus's session stopped. Restart it so it picks its ticket back up.",
    verb: "restart Gus",
  },
  short: "Gus stopped",
  what: "its session stopped",
  why: "nothing runs its ticket until it is back",
};

const HOST: Alert = {
  clears: "the process that raised it clears it, or at 12:05 PM",
  since: new Date(Date.now() - 12 * 60_000).toISOString(),
  detail: null,
  keys: ["host:memory-pressure:1796644800.000"],
  remedy: null,
  sessions: [],
  tasks: {},
  short: "builds paused",
  what: "builds paused",
  why: "memory at 82%: the oldest build keeps running",
};

const meta = {
  args: { alerts: [STOPPED], main: "Leda", now: Date.now(), readAt: Date.now() - 4_000 },
  component: Alerts,
  decorators: [withPanel],
  title: "Organisms/Workspace/Alerts",
} satisfies Meta<typeof Alerts>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One alert, drawn whole, with its remedy, what clears it and when it last held. */
export const One: Story = {};

/** Several, folded to one row that names each. */
export const Several: Story = { args: { alerts: [STOPPED, HOST] } };

/** A host alert, raised through the API by a process outside overlordd: its own words, no remedy, only Dismiss. */
export const Host: Story = { args: { alerts: [HOST] } };

/** No main session yet: the alert offers only Dismiss. */
export const NoMain: Story = { args: { main: null } };

const CREW = ["Ann", "Bob", "Cleo", "Dov", "Eve", "Finn", "Gus", "Hal"];

/** One alert naming eight stopped sessions: its remedy's label is long, and wraps on a phone rather than running off its edge. */
export const ManySessions: Story = {
  args: {
    alerts: [
      {
        sessions: CREW,
        tasks: { Ann: "Sweep the README" },
        detail: null,
        keys: CREW.map((a) => `pane:${a}`),
        remedy: stoppedRemedy(CREW),
        clears: "Ann, Bob, Cleo, Dov, Eve, Finn, Gus and Hal run again",
        since: null,
        short: "8 stopped",
        what: "stopped",
        why: stoppedWhy("ended", CREW.length),
      },
    ],
  },
};
