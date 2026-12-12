import type { Meta, StoryObj } from "@storybook/react-vite";
import {
  ArrowDownLeftIcon,
  ArrowUpIcon,
  ArrowUpRightIcon,
  BrainIcon,
  CircleXIcon,
  InfoIcon,
  ListEndIcon,
  ListTreeIcon,
  WrenchIcon,
} from "lucide-react";
import { expect, userEvent, waitFor } from "storybook/test";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { NOW } from "../../../.storybook/app";
import { EVENT_PROSE, EventLine } from "./EventLine";
import { When } from "./Message";

const LONG =
  "QUESTION: [privileged-access] the vault tool needs a second reviewer before it can read the deploy keys; should I ask RubberyElion to assign one, or wait for the user's call on D4?";

const meta = {
  component: EventLine,
  decorators: [
    (Story) => (
      <div className="reading w-[min(36rem,90vw)]">
        <Story />
      </div>
    ),
  ],
  title: "Features/Chat/EventLine",
} satisfies Meta<typeof EventLine>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A work summary: what it did and for how long, one failure counted in the danger tone, the turn's start at the end. */
export const WorkSummary: Story = {
  args: {
    body: <p className={EVENT_PROSE}>Its calls, each folded on its own.</p>,
    detail: "Thought · 5 tool calls (bash ×5)",
    icon: <ListTreeIcon />,
    lead: "Worked for 54s",
    status: (
      <span className="flex items-center gap-1 text-destructive">
        <CircleXIcon aria-hidden="true" />1 failed
      </span>
    ),
    time: <When at={NOW} />,
  },
};

/** The turn is running: a spinner, no motion in the words. */
export const Working: Story = {
  args: { detail: "Thought · 2 tool calls (bash ×2)", icon: <Spinner />, lead: "Working for 12s" },
};

export const IrcIn: Story = {
  args: {
    body: <p className={EVENT_PROSE}>{LONG}</p>,
    detail: LONG,
    detailInBody: true,
    findable: true,
    icon: <ArrowDownLeftIcon />,
    lead: "FlimsyCarson → me:",
    time: <When at={NOW} />,
  },
  play: async ({ canvas }) => {
    const line = canvas.getByRole("button");
    await expect(line).toHaveAttribute("aria-expanded", "false");
    await userEvent.click(line);
    await expect(line).toHaveAttribute("aria-expanded", "true");
    await waitFor(() => expect(canvas.getByText(LONG)).toBeVisible());
  },
};

export const IrcOut: Story = {
  args: {
    body: <p className={EVENT_PROSE}>Gate is red on one test; rebasing again before I push.</p>,
    detail: "Gate is red on one test; rebasing again before I push.",
    detailInBody: true,
    icon: <ArrowUpRightIcon />,
    lead: "me → agent 4731:",
  },
};

export const Thinking: Story = {
  args: {
    body: <p className={EVENT_PROSE}>Rebase onto main, then rerun the gate.</p>,
    detail: "Rebase onto main, then rerun the gate.",
    detailInBody: true,
    icon: <BrainIcon />,
    lead: "Thinking",
  },
};

export const ToolCall: Story = {
  args: {
    body: <p className="font-mono">Successfully rebased and updated refs/heads/feat/x.</p>,
    detail: "bash: git rebase origin/main",
    icon: <WrenchIcon />,
    mono: true,
  },
};

/** A failed call opens by itself, its failure in view. */
export const ToolCallFailed: Story = {
  args: {
    body: <p className="font-mono text-destructive">1 failed: chat/Group.test.tsx</p>,
    className: "text-destructive",
    defaultOpen: true,
    detail: "bash: just test",
    icon: <CircleXIcon />,
    mono: true,
    status: <span>failed</span>,
  },
};

/** A short notice is a plain line, and carries its time. */
export const Notice: Story = {
  args: { detail: "Interrupted by user", icon: <InfoIcon />, time: <When at={NOW} /> },
};

/** A notice the line would cut opens to its words in full. */
export const LongNotice: Story = {
  args: { detail: LONG, icon: <InfoIcon />, time: <When at={NOW} />, wraps: true },
  play: async ({ canvas }) => {
    const line = canvas.getByRole("button");
    await userEvent.click(line);
    await expect(line).toHaveAttribute("aria-expanded", "true");
  },
};

/** A message queued for the session, with the actions that act on it in place of a time. */
export const Queued: Story = {
  args: {
    actions: (
      <Button size="xs" variant="outline">
        Stop and send
      </Button>
    ),
    detail: "And then rebase #588.",
    icon: <ListEndIcon />,
    lead: "Queued",
    status: "after this turn",
  },
};

export const Steering: Story = {
  args: {
    detail: "Use the https remote instead.",
    icon: <ArrowUpIcon />,
    lead: "Steering",
    status: "at next step",
  },
};
