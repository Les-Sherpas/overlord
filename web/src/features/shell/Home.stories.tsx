import type { Snapshot } from "@overlord/api/client/types.gen";
import { StreamStateContext } from "@overlord/api/shell/useChangeStream";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { MainState } from "@overlord/core/shell/mainState";
import type { RailLink } from "@overlord/core/shell/useShell";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { PAGE_MARGIN } from "@/components/page/PageHeader";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import { SessionChat } from "@/features/chat/SessionChat";
import { DockFrame } from "@/features/dock/Dock";
import { NeedsYou } from "@/features/home/NeedsYou";
import { withDock } from "../../../.storybook/dock";
import { TabBar } from "./Shell";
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
  { alarm: 0, count: 2, label: "Inbox", tip: null, to: "/inbox", words: null },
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

/** The home as the shell draws it: the rail, the main session's chat, its Brief beside it, the footer strip. */
function Window({ phone = false }: { readonly phone?: boolean }) {
  return (
    <StreamStateContext.Provider value={{ lostSince: null }}>
      <SidebarProvider className="h-svh flex-col bg-card">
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
            <DockFrame>
              <div className="min-h-0 flex-1 overflow-y-auto" style={{ padding: PAGE_MARGIN }}>
                <SessionChat
                  needs={phone ? <NeedsYou folded project={PROJECT} /> : undefined}
                  project={PROJECT}
                  session="Lead"
                />
              </div>
            </DockFrame>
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

/** The home: the main session's chat with a conversation, the composer, the Brief in the dock. */
export const Chat: Story = {};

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
