import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { userEvent, within } from "storybook/test";
import { SidebarProvider } from "@/components/ui/sidebar";
import { SessionChat } from "@/features/chat/SessionChat";
import { DockColumn } from "@/features/dock/Dock";
import { DockToggle } from "@/features/dock/DockToggle";
import { DockHost, STORY_PROJECT, withDock } from "../../../.storybook/dock";

/** A plain two-choice form, as the main session asks one, and a longer one the dialog answers. */
const DEPLOY_FORM =
  "<form><p>Billing v2 is merged. Deploy it to production now?</p>" +
  '<fieldset><legend>Deploy</legend><label><input type="radio" name="go" value="now" checked> Now</label>' +
  '<label><input type="radio" name="go" value="tonight"> Tonight</label></fieldset></form>';
const KEY_FORM =
  '<form><p>Stripe\'s test key expired. Paste the new one?</p><label>Key <input name="key"></label></form>';

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();

const [NOTE, , DOC] = fixture.status.pins;

/** The fixture's notes, with one on a pull request and one that expires, so every way a note ends shows. */
const NOTES = [
  {
    ...NOTE,
    created: ago(90),
    text: "- **Why now:** the trial ends on Friday.\n- **After:** the queue keeps its own token.",
  },
  {
    ...NOTE,
    cmd: null,
    created: ago(30),
    id: "N",
    level: "HIGH",
    text: "- **Why now:** the queue rebases every pull request alone once it lands.\n- **After:** nothing waits on you.",
    title: "Don't merge #691 by hand",
    until: { kind: "pr", ref: "Les-Sherpas/overlord#687" },
  },
  {
    ...NOTE,
    cmd: "overlord daemon restart",
    created: ago(200),
    expires: new Date(Date.now() + 18 * 3_600_000).toISOString(),
    id: "P",
    links: ["https://github.com/Les-Sherpas/overlord/releases/tag/v1.1.0"],
    text: "",
    title: "Restart the daemon once 1.1.0 is installed",
    until: null,
  },
];

/** Notes as the main session writes them now (a title, then bullets) beside a title-only one and one written the old way, as one dense line. */
const READABLE = [
  {
    ...NOTE,
    cmd: "./scripts/deploy.sh --env staging && ./scripts/deploy.sh --env production",
    created: ago(25),
    id: "BZ",
    level: "HIGH",
    links: [
      "https://github.com/acme/web/pull/593",
      "https://ci.example.org/repos/acme/web/pipeline/1842/workflow/3?ref=refs%2Fheads%2Ffeat%2Fdemo-move",
    ],
    title: "Demo service move: say go",
    text: [
      "- **What:** the move is prepared; the demo service moves to the new host once you say go.",
      "- **Why now:** the old host's certificate lapses on Friday.",
      "- **You must:** run the deploy command below, then say go.",
      "- **After:** the main session switches DNS and retires the old host.",
    ].join("\n"),
    until: { kind: "ticket", ref: "demo-move" },
  },
  {
    ...NOTE,
    cmd: "o2ctl mcp mount calendar-demo",
    created: ago(300),
    id: "Z",
    level: "MEDIUM",
    links: [],
    title: "Dentist appointment for the demo: pick a slot",
    text: [
      "1. Thu 10 Dec 14:00, Fri 11 Dec 12:30 or Tue 15 Dec 14:00: the calendar is free.",
      "2. Sign in to `calendar-demo` so CrunchyBohr can book it, or book it yourself.",
    ].join("\n"),
    until: { kind: "ticket", ref: "dentist-slot" },
  },
  {
    ...NOTE,
    cmd: null,
    created: ago(40),
    id: "S",
    level: "NONE",
    links: [],
    text: "",
    title: "Slack login expired: log in again",
    until: null,
  },
  {
    ...NOTE,
    cmd: "overlord upgrade",
    created: ago(500),
    id: "O",
    level: "LOW",
    links: [],
    text: [
      "- **You must:** run `./scripts/deploy.sh --env staging` first, then `./scripts/deploy.sh --env production` before the move.",
      "- **Why now:** the old host is retired once DNS has switched, so there is no way back after that.",
    ].join("\n"),
    title: "Demo service move ready: say go",
    until: null,
  },
];

/** The main session's documents: a report and a plan. */
const DOCS = [
  { ...DOC, created: ago(45) },
  {
    ...DOC,
    created: ago(60 * 26),
    id: "Q",
    path: "/tmp/ws/docs/plans/2027-01-14-billing-v2-rollout.md",
    text: "",
    title: "Billing v2 rollout plan",
  },
];

/** The snapshot with `pins` as its open pins. */
function withPins(pins: readonly unknown[], asks: readonly unknown[] = fixture.asks) {
  return { ...fixture, asks, status: { ...fixture.status, pins } };
}

/** The main session's two questions beside Ann's ask the Brief leaves out. */
const ASKS = [
  ...fixture.asks,
  { session: "Lead", created: ago(120), html: DEPLOY_FORM, id: 2 },
  { session: "Lead", created: ago(4), html: KEY_FORM, id: 3 },
];

/** One note per state: collapsed and open, with and without a body, a command, links, and a title alone; a title repeated by its body. */
const STATES = [
  {
    ...NOTE,
    cmd: null,
    created: ago(10),
    id: "S1",
    level: "NONE",
    links: [],
    text: "- why: the cert lapses\n- after: sign-ins stop",
    title: "Collapsed, body only",
    until: null,
  },
  {
    ...NOTE,
    cmd: null,
    created: ago(20),
    id: "S2",
    level: "HIGH",
    links: [],
    text: "- why: the cert lapses\n- after: sign-ins stop",
    title: "Open, body only",
    until: null,
  },
  {
    ...NOTE,
    cmd: "just rotate",
    created: ago(30),
    id: "S3",
    level: "MEDIUM",
    links: ["https://example.org/runbook", "https://example.org/status"],
    text: "",
    title: "Collapsed, command and links, no body",
    until: null,
  },
  {
    ...NOTE,
    cmd: "just rotate",
    created: ago(40),
    id: "S4",
    level: "CRITICAL",
    links: ["https://example.org/runbook"],
    text: "Open, command, link and a body.",
    title: "Open, everything",
    until: { kind: "pr", ref: "Les-Sherpas/overlord#687" },
  },
  {
    ...NOTE,
    cmd: null,
    created: ago(50),
    id: "S5",
    level: "LOW",
    links: [],
    text: "",
    title: "A title alone has nothing to open",
    until: null,
  },
  {
    ...NOTE,
    cmd: null,
    created: ago(60),
    id: "S6",
    level: "HIGH",
    links: [],
    text: "Body that repeats its title\n\nThe rest of the body.",
    title: "Body that repeats its title",
    until: null,
    expires: new Date(Date.now() + 21 * 3_600_000).toISOString(),
  },
];

/** A long Keep in mind: notes and documents of every level, enough to scroll. */
const MANY = Array.from({ length: 12 }, (_, i) =>
  i % 3 === 2
    ? { ...DOC, created: ago(i * 50), id: `D${i}`, text: "", title: `Weekly report ${12 - i}` }
    : {
        ...NOTE,
        created: ago(i * 40),
        id: `M${i}`,
        level: ["CRITICAL", "HIGH", "MEDIUM", "LOW", "NONE"][i % 5] ?? "NONE",
        text: "Check the staging deploy before the release train leaves.",
        title: `Note ${i + 1}`,
      },
);

/** What ended in the last week, each with why: the sweeper's evidence, a pull request, a ticket, marked done. */
const ENDED = [
  {
    ...NOTE,
    done: ago(35),
    ended: "swept",
    evidence: "`overlord mcp-auth status` lists no expired login for Slack",
    expires: null,
    id: "S1",
    title: "Sign in to Slack again",
  },
  {
    ...NOTE,
    done: ago(120),
    ended: "pr",
    evidence: null,
    id: "S2",
    title: "Don't merge #691 by hand",
    until: { kind: "pr", ref: "Les-Sherpas/overlord#691" },
  },
  {
    ...NOTE,
    done: ago(600),
    ended: "ticket",
    evidence: null,
    id: "S3",
    title: "Pick the calendar wording",
    until: { kind: "ticket", ref: "questions-calendrier-5528" },
  },
  {
    ...NOTE,
    done: ago(1500),
    ended: "done",
    evidence: null,
    expires: null,
    id: "S4",
    title: "Restart Docker once the disk has room",
  },
];

/** The edges: a very long title, an unbroken token, no expiry, expired, close to expiry, many code spans, one just added. */
const EDGES = [
  {
    ...NOTE,
    cmd: null,
    created: ago(1),
    id: "FR",
    level: "MEDIUM",
    links: [],
    text: "Just added: it starts open and holds a highlight for five seconds.",
    title: "Just added: approve the CI runner quota",
    until: null,
  },
  {
    ...NOTE,
    cmd: null,
    created: ago(300),
    id: "KM",
    level: "HIGH",
    links: [],
    text: "",
    title:
      "Migrate the multilearn mobile builds to the new signing keystore and re-issue the four provisioning secrets only you can create before the store review",
    until: null,
  },
  {
    ...NOTE,
    cmd: null,
    created: ago(400),
    id: "CS",
    level: "CRITICAL",
    links: [],
    text: "Run `overlord secret set STRIPE_KEY` then `just rotate --env=production --region=us-test-1 --force` and check `a/very/long/path/that/never/breaks/nicely/at/all.ts` and `x`, `y`, `z`.",
    title: "Rotate the Stripe key before Friday",
    until: null,
    expires: new Date(Date.now() + 40 * 60_000).toISOString(),
  },
  {
    ...NOTE,
    cmd: null,
    created: ago(500),
    id: "XP",
    level: "LOW",
    links: [],
    text: "",
    title: "Reply to Ann about the invoice export",
    until: null,
    expires: new Date(Date.now() - 2 * 3_600_000).toISOString(),
  },
  {
    ...NOTE,
    cmd: null,
    created: ago(600),
    id: "UB",
    level: "NONE",
    links: [],
    text: "",
    title:
      "AReallyLongUnbrokenTitleTokenThatHasNoSpacesAtAllAndMustWrapInsideTheCardWithoutOverflowingXXXXXXXXXXXX",
    until: null,
  },
];

/** The Brief as the dock's resident tab, the dock a column on the right. */
const meta = {
  component: DockHost,
  decorators: [withDock],
  parameters: { layout: "fullscreen" },
  title: "Features/Brief/Brief",
} satisfies Meta<typeof DockHost>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The main session waits on two answers; notes and documents in one list, the most urgent first. */
export const Default: Story = {
  parameters: { api: { "GET /api/snapshot": withPins([...NOTES, ...DOCS], ASKS) } },
};

/** The same in the dark. */
export const DefaultDark: Story = { ...Default, globals: { theme: "dark" } };

/** No question open: Keep in mind takes the whole column. */
export const NoQuestions: Story = {
  parameters: {
    api: { "GET /api/snapshot": withPins([...NOTES, ...DOCS]) },
    dock: { folded: true },
  },
};

/** No question open, in the dark. */
export const NoQuestionsDark: Story = { ...NoQuestions, globals: { theme: "dark" } };

/** Notes written as a headline and bullets, beside a short one and an old one-line note: room between the parts. */
export const ReadableNotes: Story = {
  parameters: { api: { "GET /api/snapshot": withPins(READABLE) }, dock: { folded: true } },
};

/** The same in the dark. */
export const ReadableNotesDark: Story = { ...ReadableNotes, globals: { theme: "dark" } };

/** Every note state: the chevron toggles, the title is plain text, the level, expiry and Cite sit on the right. */
export const NoteStates: Story = {
  parameters: { api: { "GET /api/snapshot": withPins(STATES) }, dock: { folded: true } },
};

/** The same in the dark. */
export const NoteStatesDark: Story = { ...NoteStates, globals: { theme: "dark" } };

/** Edge cases at the dock's real width: long and unbroken titles, no expiry, expired, close to expiry, just added. */
export const EdgeCases: Story = {
  parameters: { api: { "GET /api/snapshot": withPins(EDGES) }, dock: { folded: true } },
};

/** The edges in the dark. */
export const EdgeCasesDark: Story = { ...EdgeCases, globals: { theme: "dark" } };

/** What ended lately: a folded Done part under the list, opened here to show title, why, when and Undo. */
export const Done: Story = {
  parameters: {
    api: {
      "GET /api/snapshot": {
        ...withPins(NOTES),
        status: { ...fixture.status, pins_done: ENDED, pins: NOTES },
      },
    },
    dock: { folded: true },
  },
  play: async ({ canvasElement }) => {
    const toggle = await within(canvasElement).findByRole("button", { name: /^Done \d+$/u });
    await userEvent.click(toggle);
  },
};

/** The same in the dark. */
export const DoneDark: Story = { ...Done, globals: { theme: "dark" } };

/** Notes only. */
export const NotesOnly: Story = {
  parameters: { api: { "GET /api/snapshot": withPins(NOTES) } },
};

/** Documents only. */
export const DocsOnly: Story = {
  parameters: { api: { "GET /api/snapshot": withPins(DOCS) } },
};

/** Many pins: the column scrolls. */
export const Many: Story = {
  parameters: { api: { "GET /api/snapshot": withPins(MANY) } },
};

/** Many pins in the dark. */
export const ManyDark: Story = { ...Many, globals: { theme: "dark" } };

/** Nothing pinned: one line says what appears here. */
export const Empty: Story = {
  parameters: { api: { "GET /api/snapshot": withPins([], []) } },
};

/** No main session yet: the tab says so in one sentence. */
export const NoMainSession: Story = {
  parameters: { api: { "GET /api/snapshot": withPins([]) }, dock: { main: null } },
};

/** Cite on a note puts it in the main session's composer as a cite block; the chat is open beside the Brief. */
export const CitingANote: Story = {
  parameters: {
    api: {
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
        workspace: STORY_PROJECT,
        working: false,
      },
      "GET /api/sessions/Lead/thinking": { current: "low", levels: ["off", "low"], model: null },
      "GET /api/sessions/Lead/transcript": {
        entries: [],
        above: 0,
        before: null,
        lines: 0,
        next: "0",
        reset: null,
        session: "/sessions/lead.jsonl",
      },
      "GET /api/settings": { rows: [], sections: [], tabs: [] },
      "GET /api/snapshot": withPins(NOTES),
      "POST /api/sessions/Lead/prompt": { prompted: true, session: "Lead" },
    },
  },
  render: () => (
    <SidebarProvider className="h-[52rem] min-h-0 bg-card">
      <div className="min-w-0 flex-1 p-4">
        <SessionChat project={STORY_PROJECT} session="Lead" />
      </div>
      <DockColumn />
    </SidebarProvider>
  ),
};

/** Folded, the page head's dock button: the main session's two questions counted in the warn tone. */
export const Button: Story = {
  parameters: {
    api: { "GET /api/snapshot": withPins([...NOTES, ...DOCS], ASKS) },
    dock: { folded: true },
  },
  render: () => (
    <div className="flex justify-end p-4">
      <DockToggle />
    </div>
  ),
};

/** The button in the dark. */
export const ButtonDark: Story = { ...Button, globals: { theme: "dark" } };

/** The button while nothing waits on the user. */
export const ButtonQuiet: Story = {
  ...Button,
  parameters: {
    api: { "GET /api/snapshot": withPins([...NOTES, ...DOCS]) },
    dock: { folded: true },
  },
};

/** The snapshot with the workspace's sweeper session, in the given state. */
function withSweeper(status: "idle" | "working") {
  const base = withPins([...NOTES, ...DOCS]);
  return {
    ...base,
    status: {
      ...base.status,
      sessions: [
        ...fixture.status.sessions,
        { ...fixture.status.sessions[0], name: "Sweep", profile: "sweeper", status },
      ],
    },
  };
}

/** The sweeper is going through the notes: its face is awake at the end of the title and the cards light up in turn. */
export const Sweeping: Story = {
  parameters: { api: { "GET /api/snapshot": withSweeper("working") }, dock: { folded: true } },
};

/** The same in the dark. */
export const SweepingDark: Story = { ...Sweeping, globals: { theme: "dark" } };

/** Between runs: the face rests and nothing moves. */
export const SweeperResting: Story = {
  parameters: { api: { "GET /api/snapshot": withSweeper("idle") }, dock: { folded: true } },
};
