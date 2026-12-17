import type {
  AskJson,
  BlockerJson,
  NodeApproval,
  Snapshot,
  UserApproval,
} from "@overlord/api/client/types.gen";
import { StreamStateContext } from "@overlord/api/shell/useChangeStream";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { MainState } from "@overlord/core/shell/mainState";
import type { RailLink } from "@overlord/core/shell/useShell";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useEffect } from "react";
import { expect, fn, waitFor } from "storybook/test";
import { HeaderEdgeContext, PAGE_MARGIN } from "@/components/page/PageHeader";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import { BlockersButton } from "@/features/blockers/BlockersButton";
import { BLOCKERS } from "@/features/blockers/fixtures";
import { SessionChat } from "@/features/chat/SessionChat";
import { DockFrame } from "@/features/dock/Dock";
import { DockToggle } from "@/features/dock/DockToggle";
import { NotifyLayer } from "@/features/notify/NotifyLayer";
import { QuestionsButton } from "@/features/questions/QuestionsButton";
import { postFailure, postNotice } from "@/lib/notify";
import { withDock } from "../../../.storybook/dock";
import { MainOffline } from "./MainOffline";
import { NotAnswering } from "./NotAnswering";
import { SHELL_FRAME, TabBar } from "./Shell";
import { SidebarRailPanel } from "./SidebarRailPanel";
import { StatusStrip } from "./StatusStrip";

const PROJECT = "/test/workspace";
/** The fixture's main session is not bound; the home story's is, so the strip and the rail say it is running. */
const SNAPSHOT: Snapshot = snapshotOf({
  ...fixture,
  status: { ...fixture.status, main_bound: true },
});
/** Idle, as the chat's status says it: the tab and the head never disagree. */
const MAIN: MainState = { asks: 1, name: "Lead", state: "Idle", tone: "idle" };

const LINKS: readonly RailLink[] = [
  { alarm: 1, count: 3, label: "Tasks", tip: null, to: "/tasks", words: null },
  { alarm: 0, count: 2, label: "Messages", tip: null, to: "/messages", words: null },
  { alarm: 0, count: 3, label: "Notes", tip: null, to: "/notes", words: null },
  { alarm: 0, count: 1, label: "Processes", tip: null, to: "/processes", words: null },
  { alarm: 0, count: 2, label: "Roles & jobs", tip: null, to: "/roles", words: null },
  { alarm: 0, count: null, label: "Schedules", tip: null, to: "/schedules", words: null },
];

function say(role: "user" | "assistant" | "thinking", key: string, text: string, at: number) {
  return { at, id: null, key, role, text, ts: null };
}

const START = 1_800_000_000_000;
const ENTRIES = [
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
    text: "#741 gate green, waiting on its reviewer",
    ts: null,
  },
  say(
    "assistant",
    "assistant:1",
    "The queue is moving. **#741** has a green gate and waits on its reviewer, who picked it up four minutes ago; nothing to rebase.\n\nBehind it, **#742** and **#745** are queued on their heads. Once #741 merges the queue rebases both, and the next merge should land within the hour.",
    START + 74_000,
  ),
  say("user", "user:2", "And the review on #742?", START + 300_000),
  say(
    "assistant",
    "assistant:2",
    "Approved at `b62e750`; it merges once #741 lands. To watch it:\n\n```sh\noverlord merge status --repo Les-Sherpas/overlord | grep -E '#74[125]'\n```",
    START + 310_000,
  ),
];

/** A stream lost long enough ago for the not-answering banner. */
const LOST_SINCE = Date.now() - 10 * 60_000;

/** Posts what would pop up: a decision from a session and a failure the owner caused. */
function Notices() {
  useEffect(() => {
    postNotice({
      action: { label: "Answer", run: () => undefined },
      area: "Ask",
      cause: "agent",
      kind: "decision",
      session: "Ann",
      title: "Ship it?",
    });
    postFailure("Couldn't send", "The network dropped the request.", { area: "Chat" });
  }, []);
  return null;
}

/**
 * The home as the shell draws it: the rail, the main session's chat, its dock beside it, the footer strip. `alarms`
 * adds everything that can call for the owner at once: the not-answering and main-offline banners, and pop-ups.
 */
function Window({
  phone = false,
  alarms = false,
}: {
  readonly phone?: boolean;
  readonly alarms?: boolean;
}) {
  return (
    <StreamStateContext.Provider value={{ lostSince: alarms ? LOST_SINCE : null }}>
      <SidebarProvider className={SHELL_FRAME}>
        {alarms ? (
          <>
            <NotifyLayer />
            <Notices />
            <NotAnswering />
            <MainOffline home main="Lead" mainWord="Lead" now={Date.now()} project={PROJECT} />
          </>
        ) : null}
        <div className="relative flex min-h-0 w-full flex-1">
          <SidebarRailPanel
            child={null}
            links={LINKS}
            main={MAIN}
            mainWord="Lead"
            onHome
            pathname="/"
            project={PROJECT}
            section="/"
            vocab={{}}
            workspace="Brisk Harbor"
          />
          <SidebarInset className="min-w-0 overflow-clip">
            <HeaderEdgeContext
              value={{
                bell: null,
                blockers: <BlockersButton />,
                dockToggle: <DockToggle />,
                questions: <QuestionsButton />,
              }}
            >
              <DockFrame>
                <div className="min-h-0 flex-1 overflow-y-auto" style={{ padding: PAGE_MARGIN }}>
                  <SessionChat project={PROJECT} session="Lead" />
                </div>
              </DockFrame>
            </HeaderEdgeContext>
          </SidebarInset>
        </div>
        {phone ? (
          <TabBar
            home
            links={LINKS}
            main={MAIN}
            mainWord="Lead"
            pathname="/"
            project={PROJECT}
            section="/"
            todosOn
          />
        ) : (
          <StatusStrip onSettings={fn()} project={PROJECT} session="Lead" />
        )}
      </SidebarProvider>
    </StreamStateContext.Provider>
  );
}

const meta = {
  component: Window,
  decorators: [withDock],
  parameters: {
    api: {
      "GET /api/snapshot": SNAPSHOT,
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
        entries: ENTRIES,
        above: 0,
        before: null,
        lines: 0,
        next: "0",
        reset: null,
        session: "/sessions/lead.jsonl",
      },
    },
    docs: { story: { inline: false } },
    layout: "fullscreen",
  },
  title: "Features/Shell/Home",
} satisfies Meta<typeof Window>;

export default meta;
type Story = StoryObj<typeof meta>;

/**
 * The home: the main session's chat with a conversation, the composer, the Questions button in the head. The head's
 * Terminal and Questions buttons are one family: one height, 4px apart.
 */
export const Chat: Story = {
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
export const ChatDark: Story = { globals: { theme: "dark" } };

/** On a phone: the chat above the tab bar, the rail behind its More. */
export const OnAPhone: Story = {
  args: { phone: true },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/**
 * On a phone as a real session fills it: a long model name, its thinking level and its context share in the composer's
 * row, all beside the 44px touch buttons. The row must keep Send inside its edge at every phone width.
 */
export const OnAPhoneWithAModel: Story = {
  args: { phone: true },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
  parameters: {
    api: {
      ...meta.parameters.api,
      "GET /api/sessions/Lead/status": {
        ...meta.parameters.api["GET /api/sessions/Lead/status"],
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
    args: { alarms, phone },
    ...(phone ? { globals: { viewport: { isRotated: false, value: "mobile1" } } } : {}),
    parameters: {
      api: {
        ...meta.parameters.api,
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
export const OnAPhoneNothingWaits: Story = homeWith({});

/** On a phone with one ask waiting. */
export const OnAPhoneOneWaits: Story = homeWith({ asks: [SHIP_IT] });

/**
 * On a phone as Loup saw it: three sessions stalled, and an approval answered a minute ago that ran. Only the stalled
 * sessions wait on the owner.
 */
export const OnAPhoneStalledAndAnswered: Story = homeWith({
  approvals: [ranJustNow()],
  stalled: ["Ann", "Bob", "Cy"],
});

/**
 * On a phone with five things waiting: a long ask, a one-tap ask, a stalled session, an admin merge and a node's
 * command; and an approval already answered, which waits on nobody.
 */
export const OnAPhoneFiveWait: Story = homeWith({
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
export const OnAPhoneEverythingAtOnce: Story = homeWith(EVERYTHING);

/** At the desk with everything at once, the Questions list one tap away: rule one's case at the desk. */
export const AtTheDeskEverythingAtOnce: Story = homeWith({ ...EVERYTHING, phone: false });

const APT_CARD = {
  actions: [
    { danger: false, default: true, id: "fix", label: "Fix it" },
    { danger: false, default: false, id: "later", label: "Later" },
  ],
  body: "<p>The apt publish step timed out twice this week, both times on the upload of the arm64 deb.</p><ul><li>Raise the step's timeout from 10 to 20 minutes</li><li>Retry the upload once before failing</li></ul>",
  id: "apt-timeout",
  title: "Fix the OMP apt publish timeout?",
};

const PANEL_CARD = {
  actions: [
    { danger: false, default: true, id: "install", label: "Install" },
    { danger: false, default: false, id: "revise", label: "Revise" },
    { danger: true, default: false, id: "drop", label: "Drop it" },
  ],
  body: "<h3>Tasks panel v2</h3><p>One row per open task: its title, its slot and what it waits on, the oldest first.</p><table><tr><th>Task</th><th>Waits on</th></tr><tr><td>apt-timeout</td><td>review</td></tr><tr><td>card-body-theme</td><td>CI</td></tr></table>",
  id: "tasks-panel",
  title: "Install the Tasks panel v2?",
};

/** A `card` call as the transcript holds it. */
function cardEntry(call: string, card: typeof APT_CARD, at: number) {
  return {
    action_card: card,
    at,
    call: { id: call, name: "card" },
    id: null,
    key: `card:${call}`,
    role: "card",
    text: card.title,
    ts: null,
  };
}

/** The pending row of the Tasks panel card, as the snapshot lists it: its buttons as a form, and the card. */
const PANEL_ASK: AskJson = {
  call: "toolu_panel",
  card: PANEL_CARD,
  created: ASKED,
  html: '<form><fieldset><legend>Install the Tasks panel v2?</legend><label><input type="radio" name="action" value="install" checked> Install</label><label><input type="radio" name="action" value="revise"> Revise</label><label><input type="radio" name="action" value="drop"> Drop it</label></fieldset><label>Note (optional) <textarea name="note"></textarea></label></form>',
  id: 5,
  session: "Lead",
  slug: null,
  urgent: null,
};

const CARD_ENTRIES = [
  ...ENTRIES,
  say(
    "assistant",
    "assistant:3",
    "The OMP apt publish timed out again on the arm64 deb.",
    START + 400_000,
  ),
  cardEntry("toolu_apt", APT_CARD, START + 401_000),
  say(
    "user",
    "user:3",
    '[ask toolu_apt] Card "Fix the OMP apt publish timeout?": the user chose "Fix it" (fix).',
    START + 460_000,
  ),
  say(
    "assistant",
    "assistant:4",
    "On it: the timeout goes to 20 minutes with one retry. Meanwhile the Tasks panel v2 is built.",
    START + 470_000,
  ),
  cardEntry("toolu_panel", PANEL_CARD, START + 480_000),
];

/** The main session's chat after two cards with buttons: one answered, one waiting in the Questions list. */
function withCards(phone: boolean): Story {
  const base = homeWith({ asks: [PANEL_ASK], phone });
  return {
    ...base,
    parameters: {
      api: {
        ...base.parameters?.["api"],
        "GET /api/sessions/Lead/transcript": {
          ...meta.parameters.api["GET /api/sessions/Lead/transcript"],
          entries: CARD_ENTRIES,
        },
      },
    },
  };
}

/** At the desk, after two cards: the chat shows the conversation, the cards wait in the Questions list. */
export const AtTheDeskWithCards: Story = withCards(false);

/** On a phone, after two cards. */
export const OnAPhoneWithCards: Story = withCards(true);
