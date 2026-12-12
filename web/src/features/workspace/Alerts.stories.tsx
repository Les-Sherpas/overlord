import { stoppedRemedy, stoppedWhy } from "@overlord/core/workspace/alerts";
import type { Meta, StoryObj } from "@storybook/react-vite";
import type { ComponentProps } from "react";
import { withPanel } from "../../../.storybook/app";
import { Alerts } from "./Alerts";

type Alert = ComponentProps<typeof Alerts>["alerts"][number];

const STUCK: Alert = {
  sessions: ["Eve"],
  tasks: { Eve: "Bust the asset cache" },
  detail: '429 Too Many Requests: "rate_limit_error"',
  keys: ["incident:Eve:1800000000"],
  remedy: {
    message:
      'Eve is stuck on anthropic/claude-opus: the provider answers "429". Switch Eve to a model that works.',
    verb: "switch Eve's model",
  },
  short: "Eve stuck",
  what: "stuck on anthropic/claude-opus",
  why: "the model's provider keeps failing its requests, so it can't work",
};

const STOPPED: Alert = {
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
  args: { alerts: [STUCK], main: "Leda" },
  component: Alerts,
  decorators: [withPanel],
  title: "Features/Workspace/Alerts",
} satisfies Meta<typeof Alerts>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One alert, drawn whole, with its remedy and its provider error in Details. */
export const One: Story = {};

/** Several, folded to one row that names each. */
export const Several: Story = { args: { alerts: [STUCK, STOPPED] } };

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
        short: "8 stopped",
        what: "stopped",
        why: stoppedWhy("ended", CREW.length),
      },
    ],
  },
};
