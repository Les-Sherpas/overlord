import type {
  ProcessesView,
  SessionStatus,
  UpgradeStatus,
  UsageStatus,
} from "@overlord/api/client/types.gen";
import { StreamStateContext } from "@overlord/api/shell/useChangeStream";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, within } from "storybook/test";
import { SidebarProvider } from "@/components/ui/sidebar";
import { StatusStrip } from "./StatusStrip";

const PROJECT = "/test/workspace";
/** Resets count down on the real clock: the fixture's times are relative to now. */
const NOW = Date.now();
const HOUR = 3_600_000;

const UPGRADE: UpgradeStatus = {
  check_error: null,
  checked_ts: Math.floor(NOW / 1000) - 3600,
  host_says: "Upgrade now installs the release on this server at once, with apt.",
  installs_now: true,
  log_tail: null,
  installed: "6.3.0",
  installed_commit: "a".repeat(40),
  installed_why: null,
  last_requested_ts: null,
  latest: "6.3.0",
  notes_url: null,
  outcome: null,
  requested_ts: null,
  state: "current",
  target: null,
  workspace: PROJECT,
};

const MIMIC: UsageStatus = {
  at: NOW,
  status: {
    proxyRunning: true,
    usage: {
      accounts: [
        {
          fiveHour: { resetsAt: NOW + HOUR, usedPct: 25 },
          label: "Work - 20x",
          lastError: null,
          sevenDay: { resetsAt: NOW + 48 * HOUR, usedPct: 43 },
          stale: false,
        },
      ],
      lockout: null,
      pace: { short: 0.64, sustainable: 1.05 },
      pool: { approx: false, nextResetAt: NOW + 24 * HOUR, staleSince: null, usedPct: 34 },
      prediction: null,
      projection: { at: NOW + 24 * HOUR, state: "ready", usedPctAtReset: 61.7 },
    },
  },
};

const SESSION: SessionStatus = {
  asks: [],
  compacting: false,
  context: { percent: 41, tokens: 82_000, window: 200_000 },
  main: true,
  profile: "lead",
  ready: true,
  running: true,
  session: "Lead",
  session_file: "s",
  working: false,
  workspace: PROJECT,
};

const AXIS = {
  builds: 0,
  left: 9000,
  measured: null,
  other: 0,
  reserve: 1000,
  sessions: 0,
  total: 10_000,
};

const QUEUE: ProcessesView = {
  cpu: AXIS,
  enabled: true,
  entries: [
    {
      command: "cargo nextest run",
      cwd: "/repo",
      footprint: { error: "", status: "ready" },
      id: "ann.r1",
      load: "heavy",
      loadBy: null,
      position: 0,
      running: true,
      service: false,
      session: "Ann",
      since: NOW - 60_000,
      ticket: null,
      untrackedBy: null,
      workspace: PROJECT,
    },
  ],
  held: null,
  ram: AXIS,
  sessions: 1,
  source: "measured",
};

const API = {
  "GET /api/agent-counts": { agents: 5, sessions: 6, subagents: 3 },
  "GET /api/processes": QUEUE,
  "GET /api/sessions/Lead/status": SESSION,
  "GET /api/upgrade": UPGRADE,
  "GET /api/usage/status": MIMIC,
};

/** The strip at the foot of a window-wide frame, as the shell draws it. */
function Framed({
  project,
  session,
}: {
  readonly project: string | null;
  readonly session: string | null;
}) {
  return (
    <StreamStateContext.Provider value={{ lostSince: null }}>
      <SidebarProvider className="min-h-64 flex-col justify-end">
        <StatusStrip onSettings={fn()} project={project} session={session} />
      </SidebarProvider>
    </StreamStateContext.Provider>
  );
}

const meta = {
  args: { project: PROJECT, session: "Lead" },
  component: Framed,
  parameters: { api: API, docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Features/Shell/StatusStrip",
} satisfies Meta<typeof Framed>;

export default meta;
type Story = StoryObj<typeof meta>;

/**
 * Every cell: overlordd at the left; the agent counts, usage, the session's context and the queue at the right; 28px
 * with its rule.
 */
export const Full: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const strip = canvas.getByRole("contentinfo");
    const server = await canvas.findByRole("button", { name: /^overlord 6\.3\.0: Up to date/u });
    const counts = await canvas.findByRole("button", {
      name: "6 sessions · 5 agents · 3 subagents",
    });
    const usage = await canvas.findByRole("button", { name: /^Subscription Usage/u });
    await canvas.findByRole("status");
    const queue = await canvas.findByRole("link", { name: /1 running/u });
    expect(counts.getBoundingClientRect().right).toBeLessThanOrEqual(
      usage.getBoundingClientRect().left,
    );
    expect(strip.getBoundingClientRect().height).toBe(28);
    // overlordd's words start on the heads' 16px inset.
    const dot = server.firstElementChild;
    if (dot === null) throw new Error("overlordd's cell has no dot");
    expect(dot.getBoundingClientRect().left - strip.getBoundingClientRect().left).toBe(16);
    // overlordd at the left, the rest pushed to the right end, the queue last.
    expect(server.getBoundingClientRect().right).toBeLessThan(usage.getBoundingClientRect().left);
    expect(strip.getBoundingClientRect().right - queue.getBoundingClientRect().right).toBe(8);
  },
};

/** No session's context to show: usage and the queue alone at the right. */
export const NoContext: Story = { args: { session: null } };

/** The workspace not known yet: overlordd's cell alone, and the strip keeps its height. */
export const NoWorkspace: Story = {
  args: { project: null },
  play: async ({ canvasElement }) => {
    const strip = within(canvasElement).getByRole("contentinfo");
    await within(strip).findByRole("button", { name: /^overlord/u });
    expect(within(strip).queryByRole("link")).toBeNull();
    expect(strip.getBoundingClientRect().height).toBe(28);
  },
};
