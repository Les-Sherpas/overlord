import type {
  AskJson,
  BlockerJson,
  NodeApproval,
  Snapshot,
  UserApproval,
} from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor } from "storybook/test";
import { BLOCKERS } from "@/features/blockers/fixtures";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { STORY_PROJECT as PROJECT, withDock } from "../../../.storybook/dock";
import { withShell } from "../../../.storybook/shell";
import { SessionChat } from "./SessionChat";

const PHONE = { viewport: { isRotated: false, value: "mobile1" } };

// A worker, Ann, on `/sessions/Ann`.

const RAW = { ...fixture, status: { ...fixture.status, main_bound: true } };

/** Ann works on `fix-login` and waits on nothing the snapshot can name; no question waits. */
const SNAPSHOT: Snapshot = snapshotOf({ ...RAW, asks: [] });

type Subject = (typeof fixture.table.subjects)[number];
const CI_RUNNING = {
  detail: "CI on #742 is running.",
  kind: "ci_running",
  text: "Waiting on CI · #742",
} as const;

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

const LONG = "worker-fix-login-redirect";
/** A worker with a long name, on a copy of Ann's task. */
const LONG_NAMED = snapshotOf({
  ...RAW,
  asks: [],
  status: {
    ...RAW.status,
    sessions: [
      ...RAW.status.sessions,
      { ...RAW.status.sessions[0], name: LONG, profile: "worker", status: "idle" },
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
        slug: "long-name-login-redirect",
        title: "Fix the login redirect again",
        waiting: CI_RUNNING,
      },
    ],
  },
});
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

// The main session, Lead, on the home `/`.

/** The fixture's main session is not bound; the home story's is, so the strip and the rail say it is running. */
const HOME_SNAPSHOT: Snapshot = snapshotOf({
  ...fixture,
  status: { ...fixture.status, main_bound: true },
});

const HOME_ENTRIES = [
  say("user", "user:1", "Is the merge queue moving? Rebase #741 if it is stuck.", START),
  say("thinking", "thinking:1", "The queue's head is #741: read its row.", START + 2_000),
  {
    at: START + 4_000,
    call: { id: "c1", name: "bash" },
    id: null,
    key: "tool:c1",
    role: "tool",
    text: "bash: overlord merge status",
    ts: null,
  },
  {
    at: START + 9_000,
    call: { id: "c1", name: "bash" },
    id: null,
    key: "result:c1",
    role: "result",
    text: "#741 gate green, self-review recorded",
    ts: null,
  },
  say(
    "assistant",
    "assistant:1",
    "The queue is moving. **#741** has a green gate and a self-review on its head, and was called four minutes ago; nothing to rebase.\n\nBehind it, **#742** and **#745** are queued on their heads. Once #741 merges the queue rebases both, and the next merge should land within the hour.",
    START + 74_000,
  ),
  say("user", "user:2", "And #742?", START + 300_000),
  say(
    "assistant",
    "assistant:2",
    "Self-reviewed at `b62e750`; it merges once #741 lands. To watch it:\n\n```sh\noverlord merge status --repo Les-Sherpas/overlord | grep -E '#74[125]'\n```",
    START + 310_000,
  ),
];

/** The main session Lead's page, idle, as `/` reads it. */
const HOME_API = {
  "GET /api/snapshot": HOME_SNAPSHOT,
  "GET /api/sessions/Lead/commands": { commands: [] },
  "GET /api/sessions/Lead/files": { files: [] },
  "GET /api/sessions/Lead/status": {
    asks: [],
    compacting: false,
    context: null,
    main: true,
    profile: null,
    ready: true,
    running: true,
    session: "Lead",
    session_file: null,
    workspace: PROJECT,
    working: false,
  },
  "GET /api/sessions/Lead/thinking": {
    current: "low",
    levels: ["off", "low"],
    model: { name: "auto", ref: "mimic/auto" },
  },
  "GET /api/sessions/Lead/transcript": {
    entries: HOME_ENTRIES,
    above: 0,
    before: null,
    lines: 0,
    next: "0",
    reset: null,
    session: "/sessions/lead.jsonl",
  },
};

/** The home: Lead's chat at `/`. */
const HOME = {
  args: { session: "Lead" },
  parameters: { api: HOME_API, shell: { pathname: "/" } },
} as const;

// Ann on a node gone silent.

/** Ann runs on a node gone silent: its session is parked until the node is back. */
const ASLEEP_SNAPSHOT = snapshotOf({
  ...fixture,
  status: {
    ...fixture.status,
    sessions: fixture.status.sessions.map((s) =>
      s.name === "Ann"
        ? {
            ...s,
            node: {
              load_at: "2027-01-15T07:52:40Z",
              load_average: 1.87,
              name: "laptop-work",
              online: false,
              parked: "silent",
              parked_since: "2027-01-15T07:53:30Z",
            },
          }
        : s,
    ),
  },
});

/** Ann's page while her node is asleep. */
const ASLEEP_API = {
  "GET /api/snapshot": ASLEEP_SNAPSHOT,
  "GET /api/sessions/Ann/commands": { commands: [] },
  "GET /api/sessions/Ann/files": { files: [] },
  "GET /api/sessions/Ann/status": {
    asks: [],
    compacting: false,
    context: null,
    main: false,
    profile: "worker",
    ready: true,
    running: true,
    session: "Ann",
    session_file: null,
    workspace: PROJECT,
    working: false,
  },
  "GET /api/sessions/Ann/thinking": { current: "low", levels: ["off", "low"], model: null },
  "GET /api/sessions/Ann/transcript": {
    entries: [
      {
        at: START,
        id: null,
        key: "user:1",
        role: "user",
        text: "Fix the login redirect.",
        ts: null,
      },
      {
        at: START + 60_000,
        id: null,
        key: "assistant:1",
        role: "assistant",
        text: "The guard reads the session before the cookie is set; I moved the check after it.",
        ts: null,
      },
    ],
    above: 0,
    before: null,
    lines: 0,
    next: "0",
    reset: null,
    session: "/sessions/ann.jsonl",
  },
};

const meta = {
  args: { project: PROJECT, session: "Ann" },
  component: SessionChat,
  decorators: [withShell, withDock],
  parameters: {
    api: API,
    docs: { story: { inline: false } },
    layout: "fullscreen",
    shell: { pathname: "/sessions/Ann" },
  },
  title: "Pages/Chat/SessionChat",
} satisfies Meta<typeof SessionChat>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A worker on a phone, idle after a task: IRC both ways, tool calls, a compaction, the owner's own message. */
export const Worker: Story = { globals: PHONE };

/** The same in the dark. */
export const WorkerDark: Story = { globals: { ...PHONE, theme: "dark" } };

/** Mid-turn: the composer can steer or stop it. */
export const Working: Story = {
  globals: PHONE,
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
  globals: PHONE,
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
  globals: PHONE,
  parameters: {
    api: { ...API, "GET /api/sessions/Ann/status": status({ ready: false, running: false }) },
  },
};

/** The transcript can't be read. */
export const LoadFailed: Story = {
  globals: PHONE,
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
  globals: PHONE,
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
  globals: PHONE,
  parameters: { api: { ...API, "GET /api/sessions/Ann/transcript": NEVER_ANSWERED } },
};

/** The desktop view, for comparison. */
export const Desktop: Story = {};

/** A worker whose task is done: no task under its name, so no way back to one, and the rail's button in the header. */
export const Idle: Story = { globals: PHONE, parameters: { api: apiOf("Ann", DONE) } };

/** A worker on a task: the task's title under its name, a way back to it, and what it waits on a tap on the badge away. */
export const HoldingATask: Story = {
  globals: PHONE,
  parameters: { api: apiOf("Ann", WAITING_ON_CI) },
};

/** A long session name at the narrowest phone: the title keeps room beside the state and the bell. */
export const LongName: Story = {
  globals: PHONE,
  args: { session: LONG },
  parameters: {
    api: apiOf(LONG, LONG_NAMED, { profile: "worker" }),
    shell: { pathname: `/sessions/${LONG}` },
  },
};

/** The worker's blocking form has no call in the conversation: it waits over the message box, answerable there. */
export const AskOverTheComposer: Story = {
  globals: PHONE,
  parameters: {
    api: {
      ...API,
      "GET /api/snapshot": { ...SNAPSHOT, asks: [{ ...ASK, call: null }] },
      "GET /api/sessions/Ann/status": status({ asks: [{ ...ASK, call: null }] }),
    },
  },
};

/**
 * The home: the main session's chat with a conversation, the composer, the Questions button in the head. The head's
 * Terminal and Questions buttons are one family: one height, 4px apart.
 */
export const Home: Story = {
  ...HOME,
  play: async ({ canvasElement }) => {
    const head = canvasElement.querySelector("header");
    await waitFor(() => expect(head?.querySelector('[title="Questions"]')).not.toBeNull());
    const terminal = head?.querySelector('[aria-label="Open a terminal"]')?.getBoundingClientRect();
    const questions = head?.querySelector('[title="Questions"]')?.getBoundingClientRect();
    await expect(terminal?.height).toBe(questions?.height);
    await expect((questions?.left ?? 0) - (terminal?.right ?? 0)).toBe(4);
  },
};

/** The same in the dark. */
export const HomeDark: Story = { ...HOME, globals: { theme: "dark" } };

/** On a phone: the chat above the tab bar, the rail behind its More. */
export const HomeOnAPhone: Story = { ...HOME, globals: PHONE };

/**
 * On a phone as a real session fills it: a long model name, its thinking level and its context share in the composer's
 * row, all beside the 44px touch buttons. The row must keep Send inside its edge at every phone width.
 */
export const HomeOnAPhoneWithAModel: Story = {
  ...HOME,
  globals: PHONE,
  parameters: {
    ...HOME.parameters,
    api: {
      ...HOME_API,
      "GET /api/sessions/Lead/status": {
        ...HOME_API["GET /api/sessions/Lead/status"],
        context: { percent: 17, tokens: 34_000, window: 200_000 },
      },
      "GET /api/sessions/Lead/thinking": {
        current: "high",
        levels: ["off", "low", "medium", "high"],
        model: { name: "claude-opus-4-1", ref: "anthropic/claude-opus-4-1" },
      },
    },
  },
};

/** The home with what waits on the owner in place of the fixture's: the snapshot, the approvals, the node's. */
function homeWith({
  asks = [],
  blockers = [],
  stalled = [],
  approvals = [],
  nodeApprovals = [],
  phone = true,
  alarms = false,
}: {
  readonly asks?: readonly AskJson[];
  readonly blockers?: readonly BlockerJson[];
  readonly stalled?: readonly string[];
  readonly approvals?: readonly UserApproval[];
  readonly nodeApprovals?: readonly NodeApproval[];
  readonly phone?: boolean;
  readonly alarms?: boolean;
}): Story {
  const snapshot: Snapshot = snapshotOf({
    ...fixture,
    asks,
    blockers,
    status: { ...fixture.status, main_bound: true },
    table: {
      ...fixture.table,
      subjects: fixture.table.subjects.map((s) =>
        s.session !== null && stalled.includes(s.session)
          ? {
              ...s,
              alerts: [
                {
                  detail: `${s.session}'s wait has been open since 07:40, with nothing overlord holds to explain it`,
                  kind: "stall",
                  since: null,
                },
              ],
            }
          : s,
      ),
    },
  });
  return {
    args: HOME.args,
    ...(phone ? { globals: PHONE } : {}),
    parameters: {
      shell: { alarms, pathname: "/" },
      api: {
        ...HOME_API,
        "GET /api/approvals": { approvals },
        "GET /api/node-approvals": { approvals: nodeApprovals },
        "GET /api/snapshot": snapshot,
      },
    },
  };
}

const ASKED = "2026-12-15T08:50:00Z";

/** The fixture's own ask: one plain choice, answered in a tap. */
const SHIP_IT: AskJson = { ...fixture.asks[0], created: ASKED } as AskJson;

/** A long form from the main session: a heading, prose, a long choice, checkboxes and a text box. */
const LONG_ASK: AskJson = {
  call: null,
  created: ASKED,
  html: `<form><h2>How should the release go out?</h2><p>The release pull request is green on every gate, but the apt repository's signing key rotates on Thursday and the macOS notary has been slow all week. Three ways to ship it, each with a different risk.</p><p>Whatever you pick, the changelog lists the mobile chat fix, the merge-slot renumbering and the new approvals receipts.</p><fieldset><legend>Release plan</legend><label><input type="radio" name="plan" value="now" checked> Ship today: tag now, publish the deb and the macOS build as soon as the notary answers, even if that is tonight</label><label><input type="radio" name="plan" value="thursday"> Wait for Thursday: tag after the key rotation, so the deb is signed once with the new key</label><label><input type="radio" name="plan" value="split"> Split it: publish the deb today with the old key and the macOS build on Thursday</label></fieldset><fieldset><legend>Also</legend><label><input type="checkbox" name="also" value="announce"> Announce it in #changelog</label><label><input type="checkbox" name="also" value="video"> Make the demo video tomorrow morning</label><label><input type="checkbox" name="also" value="pin"> Pin a note to watch the apt mirror for a day</label></fieldset><label>Anything the release notes must say <textarea name="notes" rows="4"></textarea></label></form>`,
  id: 2,
  session: "Lead",
  slug: null,
  urgent: null,
};

const ADMIN_MERGE: UserApproval = {
  argv: [
    "merge",
    "admin",
    "ask",
    "--repo",
    "Les-Sherpas/overlord",
    "--pr",
    "142",
    "--session",
    "Wren",
  ],
  decided: null,
  id: 4,
  requested: "2026-12-15T08:55:00Z",
  requester: "Lead",
  requester_kind: "session",
  state: "pending",
  verb: "merge admin ask",
  why: "an admin merge past the base branch policy is the user's yes",
  workspace: PROJECT,
};

/** An approval the owner answered a moment ago, which ran: nothing in it waits on them any more. */
function ranJustNow(): UserApproval {
  return {
    ...ADMIN_MERGE,
    decided: new Date(Date.now() - 30_000).toISOString(),
    id: 3,
    state: "used",
  };
}

const BREW: NodeApproval = {
  command: '/bin/bash -c "$(curl -fsSL https://brew.example/install.sh)"',
  command_sha256: "3f2a9c41d7e05b6a8c1f4e2d9b7a6c5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a",
  decided: null,
  node: "nd_7f3a0c1e9b2d4a6f8e0c2b4d6f8a0c1e",
  node_name: "laptop-demo",
  request: "ap_01JF7Q8M2X3Y4Z5A6B7C8D9E0F",
  requested: "2026-12-15T08:56:00Z",
  run_sent: false,
  script_sha256: null,
  session: "Lead",
  state: "pending",
  why: "Homebrew is not installed on this laptop; the task needs `brew install jq`.",
};

/** On a phone with nothing waiting on the owner: the chat and the composer have the whole page. */
export const HomeOnAPhoneNothingWaits: Story = homeWith({});

/** On a phone with one ask waiting. */
export const HomeOnAPhoneOneWaits: Story = homeWith({ asks: [SHIP_IT] });

/**
 * On a phone as Loup saw it: three sessions stalled, and an approval answered a minute ago that ran. Only the stalled
 * sessions wait on the owner.
 */
export const HomeOnAPhoneStalledAndAnswered: Story = homeWith({
  approvals: [ranJustNow()],
  stalled: ["Ann", "Bob", "Cy"],
});

/**
 * On a phone with five things waiting: a long ask, a one-tap ask, a stalled session, an admin merge and a node's
 * command; and an approval already answered, which waits on nobody.
 */
export const HomeOnAPhoneFiveWait: Story = homeWith({
  approvals: [ADMIN_MERGE, ranJustNow()],
  asks: [LONG_ASK, SHIP_IT],
  nodeApprovals: [BREW],
  stalled: ["Ann"],
});

/** Everything that waits on the owner and every alarm at once: the five, three more stalled sessions, both banners, pop-ups. */
const EVERYTHING = {
  alarms: true,
  approvals: [ADMIN_MERGE, ranJustNow()],
  asks: [LONG_ASK, SHIP_IT],
  blockers: BLOCKERS,
  nodeApprovals: [BREW],
  stalled: ["Ann", "Bob", "Cy"],
} as const;

/** On a phone with everything at once: rule one's case (`scripts/chat-room.ts`). */
export const HomeOnAPhoneEverythingAtOnce: Story = homeWith(EVERYTHING);

/** At the desk with everything at once, the Questions list one tap away: rule one's case at the desk. */
export const HomeAtTheDeskEverythingAtOnce: Story = homeWith({ ...EVERYTHING, phone: false });

const APT_LENS = {
  actions: [
    { danger: false, default: true, id: "fix", label: "Fix it" },
    { danger: false, default: false, id: "later", label: "Later" },
  ],
  html: "<p>The apt publish step timed out twice this week, both times on the upload of the arm64 deb.</p><ul><li>Raise the step's timeout from 10 to 20 minutes</li><li>Retry the upload once before failing</li></ul>",
  id: "apt-timeout",
  title: "Fix the OMP apt publish timeout?",
};

const PANEL_LENS = {
  actions: [
    { danger: false, default: true, id: "install", label: "Install" },
    { danger: false, default: false, id: "revise", label: "Revise" },
    { danger: true, default: false, id: "drop", label: "Drop it" },
  ],
  html: "<h3>Tasks panel v2</h3><p>One row per open task: its title, its slot and what it waits on, the oldest first.</p><table><tr><th>Task</th><th>Waits on</th></tr><tr><td>apt-timeout</td><td>review</td></tr><tr><td>card-body-theme</td><td>CI</td></tr></table>",
  id: "tasks-panel",
  title: "Install the Tasks panel v2?",
};

/** A `lens_set` call as the transcript holds it. */
function lensEntry(call: string, lens: typeof APT_LENS, at: number) {
  return {
    at,
    call: { id: call, name: "mcp__overlord_lens_set" },
    id: null,
    key: `lens:${call}`,
    lens: { id: lens.id, title: lens.title },
    role: "lens",
    text: lens.title,
    ts: null,
  };
}

/** A lens as `GET /api/lenses/{id}` answers: its HTML, its buttons and the ask raised for them. */
function lensRead(
  lens: typeof APT_LENS,
  ask: { row: number; state: "open" | "answered"; choice: string | null },
) {
  return {
    actions: lens.actions,
    ask: { id: lens.id, note: null, ...ask },
    html: lens.html,
    id: lens.id,
    placement: "chat",
    script: null,
    session: "Lead",
    set_by: "Lead",
    set_ts: 1,
    created_ts: 1,
    template: null,
    title: lens.title,
  };
}

/** The pending row of the Tasks panel lens, as the snapshot lists it: its buttons as a form, and the lens. */
const PANEL_ASK: AskJson = {
  call: "tasks-panel",
  created: ASKED,
  html: "",
  id: 5,
  lens: { actions: PANEL_LENS.actions, id: PANEL_LENS.id, title: PANEL_LENS.title },
  session: "Lead",
  slug: null,
  urgent: null,
};

const LENS_ENTRIES = [
  ...ENTRIES,
  say(
    "assistant",
    "assistant:3",
    "The OMP apt publish timed out again on the arm64 deb.",
    START + 400_000,
  ),
  lensEntry("toolu_apt", APT_LENS, START + 401_000),
  say(
    "user",
    "user:3",
    '[ask apt-timeout] Card "Fix the OMP apt publish timeout?": the user chose "Fix it" (fix).',
    START + 460_000,
  ),
  say(
    "assistant",
    "assistant:4",
    "On it: the timeout goes to 20 minutes with one retry. Meanwhile the Tasks panel v2 is built.",
    START + 470_000,
  ),
  lensEntry("toolu_panel", PANEL_LENS, START + 480_000),
];

/** The main session's chat after two lenses with buttons: one answered, one open in the chat and in the Questions list. */
function withLenses(phone: boolean): Story {
  const base = homeWith({ asks: [PANEL_ASK], phone });
  return {
    ...base,
    parameters: {
      ...base.parameters,
      api: {
        ...base.parameters?.["api"],
        "GET /api/lenses/apt-timeout": lensRead(APT_LENS, {
          choice: "fix",
          row: 4,
          state: "answered",
        }),
        "GET /api/lenses/tasks-panel": lensRead(PANEL_LENS, {
          choice: null,
          row: 5,
          state: "open",
        }),
        "GET /api/sessions/Lead/transcript": {
          ...HOME_API["GET /api/sessions/Lead/transcript"],
          entries: LENS_ENTRIES,
        },
      },
    },
  };
}

/** At the desk, after two lenses: the chat draws both, the open one with live buttons, and the Questions list holds it too. */
export const HomeAtTheDeskWithLenses: Story = withLenses(false);

/** On a phone, after two lenses. */
export const HomeOnAPhoneWithLenses: Story = withLenses(true);

/**
 * A lens set from a shell, whose `lens_set` call the transcript does not hold: the chat draws it where it was first set,
 * between the reply before and the message after.
 */
export const HomeWithALensSetFromAShell: Story = (() => {
  const base = homeWith({ asks: [], phone: false });
  const lens = {
    ...lensRead(APT_LENS, { choice: null, row: 4, state: "open" }),
    ask: null,
    actions: [],
  };
  const stored = { ...lens, created_ts: (START + 401_000) / 1000 };
  return {
    ...base,
    parameters: {
      ...base.parameters,
      api: {
        ...base.parameters?.["api"],
        "GET /api/lenses": { lenses: [stored] },
        "GET /api/lenses/apt-timeout": stored,
        "GET /api/sessions/Lead/transcript": {
          ...HOME_API["GET /api/sessions/Lead/transcript"],
          entries: LENS_ENTRIES.filter((e) => e.role !== "lens"),
        },
      },
    },
  };
})();

/** A node session whose node went silent: `laptop-work`, then `node asleep`, in the head. */
export const NodeAsleep: Story = { parameters: { api: ASLEEP_API } };

/** The same in the dark. */
export const NodeAsleepDark: Story = {
  globals: { theme: "dark" },
  parameters: { api: ASLEEP_API },
};

/** The same on a phone. */
export const NodeAsleepOnAPhone: Story = { globals: PHONE, parameters: { api: ASLEEP_API } };
