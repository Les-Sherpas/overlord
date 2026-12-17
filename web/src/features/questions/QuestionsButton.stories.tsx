import type { AskJson, NodeApproval, UserApproval } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { HeaderEdgeContext, PageHeader } from "@/components/page/PageHeader";
import { withDock } from "../../../.storybook/dock";
import { QuestionsButton } from "./QuestionsButton";

const PROJECT = "/test/workspace";
const MINUTE = 60_000;
const ago = (minutes: number) => new Date(Date.now() - minutes * MINUTE).toISOString();

const DEPLOY =
  '<form><p>Billing v2 is merged. Deploy it to production now?</p><fieldset><legend>Deploy</legend><label><input type="radio" name="go" value="now" checked> Now</label><label><input type="radio" name="go" value="tonight"> Tonight, after 22:00</label></fieldset></form>';
const KEY =
  '<form><p>Stripe\'s test key expired. Paste the new one?</p><label>Key <input name="key"></label></form>';

const ASKS: readonly AskJson[] = [
  { call: null, created: ago(120), html: DEPLOY, id: 2, session: "Lead", slug: null, urgent: null },
  {
    call: null,
    created: ago(60 * 30),
    html: KEY,
    id: 3,
    session: "Lead",
    slug: null,
    urgent: null,
  },
  {
    ...(fixture.asks[0] as AskJson),
    call: null,
    created: ago(15),
    slug: "billing-v2",
    urgent: "The release window closes at 18:00.",
  },
];

const MERGE: UserApproval = {
  argv: ["merge", "admin", "ask", "--repo", "Les-Sherpas/overlord", "--pr", "142"],
  decided: null,
  id: 4,
  requested: ago(8),
  requester: "Lead",
  requester_kind: "session",
  state: "pending",
  verb: "merge admin ask",
  why: "an admin merge past the base branch policy is the user's yes",
  workspace: PROJECT,
};

const BREW: NodeApproval = {
  command: '/bin/bash -c "$(curl -fsSL https://brew.example/install.sh)"',
  command_sha256: "3f2a9c41d7e05b6a8c1f4e2d9b7a6c5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a",
  decided: null,
  node: "nd_7f3a0c1e9b2d4a6f8e0c2b4d6f8a0c1e",
  node_name: "laptop-demo",
  request: "ap_01JF7Q8M2X3Y4Z5A6B7C8D9E0F",
  requested: ago(5),
  run_sent: false,
  script_sha256: null,
  session: "Ann",
  state: "pending",
  why: "Homebrew is not installed on this laptop.",
};

function api(
  asks: readonly AskJson[],
  approvals: readonly UserApproval[] = [],
  nodes: readonly NodeApproval[] = [],
) {
  return {
    "GET /api/approvals": { approvals },
    "GET /api/node-approvals": { approvals: nodes },
    "GET /api/snapshot": { ...fixture, asks },
  };
}

/** A page head with the Questions button at its edge, as the shell draws it. */
function Head() {
  return (
    <HeaderEdgeContext
      value={{ bell: null, blockers: null, dockToggle: null, questions: <QuestionsButton /> }}
    >
      <div className="h-96 overflow-hidden p-4">
        <PageHeader title="Tasks" />
      </div>
    </HeaderEdgeContext>
  );
}

const meta = {
  component: Head,
  decorators: [withDock],
  parameters: { dock: { folded: true }, layout: "fullscreen" },
  title: "Features/Questions/QuestionsButton",
} satisfies Meta<typeof Head>;

export default meta;
type Story = StoryObj<typeof meta>;

async function openList(canvasElement: HTMLElement) {
  const button = await within(canvasElement).findByRole("button", {
    name: /waiting on you|^Questions$/u,
  });
  await userEvent.click(button);
}

/** Nothing waits: a quiet icon with no count. */
export const Nothing: Story = { parameters: { api: api([]) } };

/** Nothing waits, the list open: one line. */
export const NothingOpen: Story = {
  parameters: { api: api([]) },
  play: async ({ canvasElement }) => {
    await openList(canvasElement);
    await expect(await within(document.body).findByText("Nothing waits on you.")).toBeTruthy();
  },
};

/** Three asks and two approvals waiting, closed: the count in the warn tone. */
export const Waiting: Story = { parameters: { api: api(ASKS, [MERGE], [BREW]) } };

/** The same in the dark. */
export const WaitingDark: Story = { ...Waiting, globals: { theme: "dark" } };

/** The list open: the main session's asks first (one past a day, in warn), then the approvals. */
export const Open: Story = {
  ...Waiting,
  play: async ({ canvasElement }) => {
    await openList(canvasElement);
  },
};

/** The open list in the dark. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };

/** The open list on a phone: a sheet from the bottom edge. */
export const OpenOnAPhone: Story = {
  ...Open,
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

const CARD_ASK: AskJson = {
  call: "toolu_panel",
  card: {
    actions: [
      { danger: false, default: true, id: "install", label: "Install" },
      { danger: false, default: false, id: "revise", label: "Revise" },
      { danger: true, default: false, id: "drop", label: "Drop it" },
    ],
    body: "<h3>Tasks panel v2</h3><p>One row per open task: its title, its slot and what it waits on, the oldest first.</p><table><tr><th>Task</th><th>Waits on</th></tr><tr><td>apt-timeout</td><td>review</td></tr><tr><td>card-body-theme</td><td>CI</td></tr></table>",
    id: "tasks-panel",
    title: "Install the Tasks panel v2?",
  },
  created: ago(12),
  html: "<form></form>",
  id: 5,
  session: "Lead",
  slug: null,
  urgent: null,
};

/** A card with buttons, answered in its row: the chat's card (title, themed body), then its buttons, a note and Decline. */
export const OpenWithCard: Story = {
  parameters: { api: api([CARD_ASK]) },
  play: async ({ canvasElement }) => {
    await openList(canvasElement);
  },
};

/** The same card in the dark. */
export const OpenWithCardDark: Story = { ...OpenWithCard, globals: { theme: "dark" } };

/** The same card on a phone's sheet. */
export const OpenWithCardOnAPhone: Story = {
  ...OpenWithCard,
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** A form that is no card, drawn in place with Send and Decline. */
export const OpenWithForm: Story = {
  parameters: { api: api([ASKS[1] as AskJson]) },
  play: async ({ canvasElement }) => {
    await openList(canvasElement);
  },
};
