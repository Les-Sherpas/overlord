import { sessionStatusQuery } from "@overlord/api/chat/query";
import type { SessionStatus } from "@overlord/api/client/types.gen";
import type { TranscriptEntry } from "@overlord/api/events";
import type { Meta, StoryObj } from "@storybook/react-vite";
import type { QueryClient } from "@tanstack/react-query";
import { expect, within } from "storybook/test";
import { NOW } from "../../../.storybook/app";
import { withReading } from "../../../.storybook/frame";
import { CompactionRow } from "./Compaction";

const SESSION = "LumpyLavoisier";
const PROJECT = "/test/workspace";

const status = (percent: number | null): SessionStatus => ({
  asks: [],
  compacting: true,
  context:
    percent === null ? null : { percent, tokens: Math.round(percent * 2000), window: 200_000 },
  ready: true,
  main: false,
  session_file: "s",
  profile: "worker",
  running: true,
  session: SESSION,
  workspace: PROJECT,
  working: false,
});

function entry(compaction: NonNullable<TranscriptEntry["compaction"]>): TranscriptEntry {
  return {
    at: NOW,
    compaction,
    id: "e1",
    key: null,
    role: "compaction",
    text: "",
    ts: "2026-11-27T09:00:00.000Z",
  };
}

const meta = {
  args: {
    entry: entry({ method: "soft", outcome: "done", tokens_before: 48210, tokens_after: 12300 }),
    project: PROJECT,
    session: SESSION,
  },
  component: CompactionRow,
  decorators: [withReading("wide", "flex flex-col")],
  title: "Molecules/Chat/Compaction",
} satisfies Meta<typeof CompactionRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Running: a spinner, the elapsed time and the meter's own share — omp reports no percentage of the pass. */
export const Running: Story = {
  args: {
    entry: entry({ reason: "threshold" }),
  },
  parameters: { api: { [`GET /api/sessions/${SESSION}/status`]: status(88) } },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByText(/Compacting the conversation/u)).toBeVisible();
    await expect(await canvas.findByText("context 88% used")).toBeVisible();
    await expect(canvas.queryByText("running")).not.toBeInTheDocument();
  },
};

const noContext = status(null);

/** A running pass that this page joined mid-pass, with no context reading or known start. */
export const RunningWithoutReading: Story = {
  args: {
    entry: { ...entry({}), at: null, ts: null },
  },
  parameters: {
    api: { [`GET /api/sessions/${SESSION}/status`]: noContext },
    seed: (client: QueryClient) => {
      client.setQueryData(sessionStatusQuery(SESSION, PROJECT).queryKey, noContext);
    },
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(canvas.getByText("running")).toBeVisible();
    await expect(canvas.queryByText(/context \d+% used/u)).not.toBeInTheDocument();
    await expect(canvas.queryByText(/^\d+s$/u)).not.toBeInTheDocument();
  },
};

/** A manual `/compact handoff`: the mode it names, and what it left. */
export const ManualHandoff: Story = {
  args: {
    entry: entry({
      method: "handoff",
      outcome: "done",
      reason: "manual",
      mode: "handoff",
      tokens_before: 120000,
      tokens_after: 18000,
    }),
  },
};

/** Skipped: there was nothing to compact; the row says so, with the reason. */
export const Skipped: Story = {
  args: {
    entry: entry({
      error: "Already compacted",
      method: "soft",
      outcome: "skipped",
      reason: "idle",
    }),
  },
  play: async ({ canvasElement }) => {
    await expect(await within(canvasElement).findByText(/skipped/u)).toBeVisible();
  },
};

/** Failed: the failure opens by itself, its error in the danger tone — never silent. */
export const Failed: Story = {
  args: {
    entry: entry({
      error: "Handoff timed out after 30s",
      method: "handoff",
      outcome: "failed",
      reason: "overflow",
      tokens_before: 90000,
    }),
  },
  play: async ({ canvasElement }) => {
    await expect(await within(canvasElement).findByText(/Handoff timed out/u)).toBeVisible();
  },
};

/** Cancelled: an abort or a `session_before_compact` hook stopped it. */
export const Cancelled: Story = {
  args: {
    entry: entry({ method: "snapcompact", outcome: "aborted", reason: "overflow" }),
  },
};

/** A dead-end warning: the pass completed but freed too little to continue. */
export const WithWarning: Story = {
  args: {
    entry: entry({
      method: "shake",
      outcome: "done",
      reason: "threshold",
      tokens_before: 70000,
      tokens_after: 69000,
      warning: "freed too little to continue",
    }),
  },
};
