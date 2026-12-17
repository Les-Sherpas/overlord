import type { Snapshot } from "@overlord/api/client/types.gen";
import { StreamStateContext } from "@overlord/api/shell/useChangeStream";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { saying, waitingOf } from "@overlord/api/testing/said";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { MainState } from "@overlord/core/shell/mainState";
import type { RailLink } from "@overlord/core/shell/useShell";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { PAGE_MARGIN } from "@/components/page/PageHeader";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import { DockFrame } from "@/features/dock/Dock";
import { TabBar } from "@/features/shell/Shell";
import { SidebarRailPanel } from "@/features/shell/SidebarRailPanel";
import { StatusStrip } from "@/features/shell/StatusStrip";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { withDock } from "../../../.storybook/dock";
import { SessionChat } from "./SessionChat";

const PROJECT = "/test/workspace";
const RAW = { ...fixture, status: { ...fixture.status, main_bound: true } };

/** Ann works on `fix-login` and waits on nothing the snapshot can name; no question waits. */
const SNAPSHOT: Snapshot = snapshotOf({ ...RAW, asks: [] });

type Subject = (typeof fixture.table.subjects)[number];
const CI_RUNNING = waitingOf(
  "ci_running",
  saying("CI running · {pr}", { pr: "#742" }),
  saying("Checks still run on {pr}.", { pr: "#742" }),
);

/** The snapshot with `fix-login` changed (`over`). */
function withTask(over: Partial<Subject>): Snapshot {
  return snapshotOf({
    ...RAW,
    asks: [],
    table: {
      ...RAW.table,
      subjects: RAW.table.subjects.map((s) => (s.slug === "fix-login" ? { ...s, ...over } : s)),
    },
  });
}

/** Ann's task is closed: she holds none. */
const DONE = withTask({ closed: "2027-01-15T09:00:00Z" });

/** Ann's task waits on CI: the reason the status's tap gives. */
const WAITING_ON_CI = withTask({ waiting: CI_RUNNING });

const LONG = "reviewer-fix-login";
/** A reviewer with a long name, on the review of Ann's task. */
const REVIEWER = snapshotOf({
  ...RAW,
  asks: [],
  status: {
    ...RAW.status,
    sessions: [
      ...RAW.status.sessions,
      { ...RAW.status.sessions[0], name: LONG, profile: "reviewer", status: "idle" },
    ],
  },
  table: {
    ...RAW.table,
    subjects: [
      ...RAW.table.subjects,
      {
        ...RAW.table.subjects[0],
        id: "H",
        session: LONG,
        slug: "review-login-redirect",
        title: "Review the login redirect fix",
        waiting: CI_RUNNING,
      },
    ],
  },
});
const MAIN: MainState = { asks: 1, name: "Lead", state: "Idle", tone: "idle" };

const LINKS: readonly RailLink[] = [
  { alarm: 1, count: 3, label: "Tasks", tip: null, to: "/tasks", words: null },
  { alarm: 0, count: 2, label: "Messages", tip: null, to: "/messages", words: null },
  { alarm: 0, count: 3, label: "Notes", tip: null, to: "/notes", words: null },
  { alarm: 0, count: 1, label: "Processes", tip: null, to: "/processes", words: null },
  { alarm: 0, count: 2, label: "Roles & jobs", tip: null, to: "/roles", words: null },
  { alarm: 0, count: null, label: "Schedules", tip: null, to: "/schedules", words: null },
];

const START = 1_800_000_000_000;
type Entry = Record<string, unknown>;
/** One transcript entry; a call or a sender is spread over it. */
const say = (role: string, key: string, text: string, at: number): Entry => ({
  at,
  id: null,
  key,
  role,
  text,
  ts: null,
});
const tool = (id: string, command: string, result: string, at: number): Entry[] => [
  { ...say("tool", `tool:${id}`, `bash: ${command}`, at), call: { id, name: "bash" } },
  { ...say("result", `result:${id}`, result, at + 3_000), call: { id, name: "bash" } },
];
const WRITE = { id: "w1", name: "write" };

/** A worker's day: the main session hands it a task over IRC, it works, reports back, and the owner steps in. */
const ENTRIES: Entry[] = [
  {
    ...say(
      "irc",
      "irc:1",
      "TASK fix-login: the login redirect loops after a cookie refresh. Find the cause, fix it with a test, open a PR.",
      START,
    ),
    from: "Lead",
  },
  say(
    "thinking",
    "thinking:1",
    "Reproduce the loop first: the guard runs before the cookie parse.",
    START + 2_000,
  ),
  ...tool(
    "c1",
    "bun test src/auth/guard.test.ts",
    "1 failed: redirects to /login with a fresh cookie",
    START + 4_000,
  ),
  ...tool(
    "c2",
    "git diff --stat",
    "src/auth/guard.ts | 12 ++++++------\nsrc/auth/guard.test.ts | 24 ++++++++++++++++++++",
    START + 60_000,
  ),
  say(
    "assistant",
    "assistant:1",
    "The guard read the session before the cookie parser ran, so a fresh cookie looked like no session and sent the user back to `/login`. I moved the guard after the parse and pinned the loop with a test.\n\nThe PR is open as **#742**; its gate is running.",
    START + 90_000,
  ),
  // Ann's report to Lead is the `write agent://<pid>` call she makes: the read carries its words and the recipient's pid
  // (`sent`), which the page names by the session that holds it.
  ...[
    {
      ...say("tool", "tool:w1", "write: agent://75372", START + 92_000),
      call: WRITE,
      sent: {
        pid: 75372,
        text: "fix-login: the guard now runs after the cookie parse; PR #742 is open and its gate is running.",
      },
    },
    { ...say("result", "result:w1", "Message delivered", START + 93_000), call: WRITE },
  ],
  say("user", "user:1", "Also check the logout path for the same ordering bug.", START + 300_000),
  say(
    "notice",
    "notice:1",
    "Compacted the session: 182k tokens summarised into 9k.",
    START + 310_000,
  ),
  say(
    "assistant",
    "assistant:2",
    "Logout clears the cookie after the guard too, but it redirects to `/` unconditionally, so it can't loop. Nothing to change there.",
    START + 320_000,
  ),
];

function status(over: Record<string, unknown> = {}) {
  return {
    asks: [],
    compacting: false,
    context: { percent: 41, tokens: 82_000, window: 200_000 },
    main: false,
    profile: "worker",
    ready: true,
    running: true,
    session: "Ann",
    session_file: null,
    workspace: PROJECT,
    working: false,
    ...over,
  };
}

/** A worker session's page as the shell draws it on `/sessions/Ann`. */
function Window({
  phone = false,
  session = "Ann",
}: {
  readonly phone?: boolean;
  readonly session?: string;
}) {
  const pathname = `/sessions/${session}`;
  return (
    <StreamStateContext.Provider value={{ lostSince: null }}>
      <SidebarProvider className="h-svh flex-col bg-card">
        <div className="relative flex min-h-0 w-full flex-1">
          <SidebarRailPanel
            child={session}
            links={LINKS}
            main={MAIN}
            mainWord="Lead"
            onHome={false}
            pathname={pathname}
            project={PROJECT}
            section="/tasks"
            vocab={{}}
            workspace="Brisk Harbor"
          />
          <SidebarInset className="min-w-0 overflow-clip">
            <DockFrame>
              <div className="min-h-0 flex-1 overflow-y-auto" style={{ padding: PAGE_MARGIN }}>
                <SessionChat project={PROJECT} session={session} />
              </div>
            </DockFrame>
          </SidebarInset>
        </div>
        {phone ? (
          <TabBar
            home={false}
            links={LINKS}
            main={MAIN}
            mainWord="Lead"
            pathname={pathname}
            project={PROJECT}
            section="/tasks"
            todosOn
          />
        ) : (
          <StatusStrip onSettings={fn()} project={PROJECT} session={session} />
        )}
      </SidebarProvider>
    </StreamStateContext.Provider>
  );
}

/** The workspace's sessions as overlordd lists them: each running one by the pid its omp answers `agent://<pid>` at. */
const SESSIONS = [
  {
    main: true,
    pid: 75_372,
    profile: "lead",
    running: true,
    session: "Lead",
    ticket: null,
    working: false,
  },
  {
    main: false,
    pid: 80_111,
    profile: "worker",
    running: true,
    session: "Ann",
    ticket: "fix-login",
    working: false,
  },
];

/** The routes of `name`'s page, over `snapshot`; `over` is what its status says besides the defaults. */
function apiOf(name: string, snapshot: Snapshot, over: Record<string, unknown> = {}) {
  return {
    "GET /api/sessions": SESSIONS,
    "GET /api/snapshot": snapshot,
    [`GET /api/sessions/${name}/commands`]: { commands: [] },
    [`GET /api/sessions/${name}/files`]: { files: [] },
    [`GET /api/sessions/${name}/status`]: status({ session: name, ...over }),
    [`GET /api/sessions/${name}/thinking`]: {
      current: "medium",
      levels: ["off", "low", "medium", "high"],
      model: { name: "claude-sonnet-4-5", ref: "anthropic/claude-sonnet-4-5" },
    },
    [`GET /api/sessions/${name}/transcript`]: {
      entries: ENTRIES,
      above: 0,
      before: null,
      lines: 0,
      next: "0",
      reset: null,
      session: "/sessions/ann.jsonl",
    },
  };
}

const API = apiOf("Ann", SNAPSHOT);

const PHONE = { viewport: { isRotated: false, value: "mobile1" } };

const meta = {
  args: { phone: true },
  component: Window,
  decorators: [withDock],
  globals: PHONE,
  parameters: { api: API, docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Features/Chat/SessionPage",
} satisfies Meta<typeof Window>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A worker on a phone, idle after a task: IRC both ways, tool calls, a compaction, the owner's own message. */
export const Worker: Story = {};

/** The same in the dark. */
export const WorkerDark: Story = { globals: { ...PHONE, theme: "dark" } };

/** Mid-turn: the composer can steer or stop it. */
export const Working: Story = {
  parameters: {
    api: {
      ...API,
      "GET /api/snapshot": snapshotOf({
        ...RAW,
        asks: [],
        status: {
          ...RAW.status,
          sessions: RAW.status.sessions.map((a) =>
            a.name === "Ann" ? { ...a, status: "working" } : a,
          ),
        },
      }),
      "GET /api/sessions/Ann/status": status({ working: true }),
    },
  },
};

const ASK_HTML =
  '<form><p>The fix touches the session guard every route uses. Open the PR now, or wait for a second look at the guard first?</p><label><input type="radio" name="go" value="open" checked> Open it now</label><label><input type="radio" name="go" value="wait"> Wait for a review</label></form>';
const ASK = { call: "toolu_ask1", created: null, html: ASK_HTML, id: 7, session: "Ann" };

/** The worker asks the owner: the ask waits in its chat. */
export const Asking: Story = {
  parameters: {
    api: {
      ...API,
      "GET /api/snapshot": { ...SNAPSHOT, asks: [ASK] },
      "GET /api/sessions/Ann/status": status({ asks: [ASK] }),
      "GET /api/sessions/Ann/transcript": {
        entries: [
          ...ENTRIES.slice(0, 7),
          {
            ...say("ask", "ask:1", ASK_HTML, START + 95_000),
            call: { id: "toolu_ask1", name: "ask" },
          },
        ],
        above: 0,
        before: null,
        lines: 0,
        next: "0",
        reset: null,
        session: "/sessions/ann.jsonl",
      },
    },
  },
};

/** The worker's process is gone: why, and asking the main session to restart it. */
export const Stopped: Story = {
  parameters: {
    api: { ...API, "GET /api/sessions/Ann/status": status({ ready: false, running: false }) },
  },
};

/** The transcript can't be read. */
export const LoadFailed: Story = {
  parameters: {
    api: {
      ...API,
      "GET /api/sessions/Ann/transcript": {
        body: { error: "transcript unreadable: permission denied" },
        status: 500,
      },
    },
  },
};

/** Nothing said yet. */
export const Empty: Story = {
  parameters: {
    api: {
      ...API,
      "GET /api/sessions/Ann/transcript": {
        entries: [],
        above: 0,
        before: null,
        lines: 0,
        next: "0",
        reset: null,
        session: "/sessions/ann.jsonl",
      },
    },
  },
};

/** The first read hasn't answered. */
export const Loading: Story = {
  parameters: { api: { ...API, "GET /api/sessions/Ann/transcript": NEVER_ANSWERED } },
};

/** The desktop view, for comparison. */
export const Desktop: Story = { args: { phone: false }, globals: {} };

/** A worker whose task is done: no task under its name, so no way back to one, and the rail's button in the header. */
export const Idle: Story = { parameters: { api: apiOf("Ann", DONE) } };

/** A worker on a task: the task's title under its name, a way back to it, and what it waits on a tap on the badge away. */
export const HoldingATask: Story = { parameters: { api: apiOf("Ann", WAITING_ON_CI) } };

/** A long session name at the narrowest phone: the title keeps room beside the state and the bell. */
export const LongName: Story = {
  args: { session: LONG },
  parameters: { api: apiOf(LONG, REVIEWER, { profile: "reviewer" }) },
};

/** The worker's blocking form has no call in the conversation: it waits over the message box, answerable there. */
export const AskOverTheComposer: Story = {
  parameters: {
    api: {
      ...API,
      "GET /api/snapshot": { ...SNAPSHOT, asks: [{ ...ASK, call: null }] },
      "GET /api/sessions/Ann/status": status({ asks: [{ ...ASK, call: null }] }),
    },
  },
};
