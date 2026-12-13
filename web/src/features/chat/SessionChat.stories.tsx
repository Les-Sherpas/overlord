import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { SidebarProvider } from "@/components/ui/sidebar";
import { withDock } from "../../../.storybook/dock";
import { SessionChat } from "./SessionChat";

const PROJECT = "/test/workspace";

/** Ann runs on a node gone silent: its session is parked until the node is back. */
const SNAPSHOT = snapshotOf({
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

const START = 1_800_000_000_000;

/** A node session's chat: its node's badge in the head, beside its state. */
function Chat() {
  return (
    <SidebarProvider>
      <div className="h-svh w-full p-4">
        <SessionChat project={PROJECT} session="Ann" />
      </div>
    </SidebarProvider>
  );
}

const meta = {
  component: Chat,
  decorators: [withDock],
  parameters: {
    api: {
      "GET /api/snapshot": SNAPSHOT,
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
    },
    layout: "fullscreen",
  },
  title: "Features/Chat/SessionChat",
} satisfies Meta<typeof Chat>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A node session whose node went silent: `laptop-work`, then `node asleep`, in the head. */
export const NodeAsleep: Story = {};

/** The same in the dark. */
export const NodeAsleepDark: Story = { globals: { theme: "dark" } };

/** The same on a phone. */
export const NodeAsleepOnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
