import type { Snapshot } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn, userEvent, within } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { withDock } from "../../../.storybook/dock";
import { NotesPage } from "./NotesPage";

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

/** The snapshot with `pins` as its open pins and `done` as what ended lately. */
function withPins(
  pins: readonly unknown[],
  done: readonly unknown[] = fixture.status.pins_done,
): Snapshot {
  return snapshotOf({ ...fixture, status: { ...fixture.status, pins, pins_done: done } });
}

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

/** A long list: notes and documents of every level, enough to scroll. */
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

/** What ended in the last week, each with why: its expiry, a pull request, a ticket, marked done. */
const ENDED = [
  {
    ...NOTE,
    done: ago(35),
    ended: "expired",
    expires: ago(35),
    id: "S1",
    title: "Sign in to Slack again",
  },
  {
    ...NOTE,
    done: ago(120),
    ended: "pr",
    id: "S2",
    title: "Don't merge #691 by hand",
    until: { kind: "pr", ref: "Les-Sherpas/overlord#691" },
  },
  {
    ...NOTE,
    done: ago(600),
    ended: "ticket",
    id: "S3",
    title: "Pick the calendar wording",
    until: { kind: "ticket", ref: "questions-calendrier-5528" },
  },
  {
    ...NOTE,
    done: ago(1500),
    ended: "done",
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

/** The Notes page in the shell's padding, the dock's provider around it for Cite and the Files tab. */
const meta = {
  args: {
    hrefOf: () => "#",
    now: Date.now(),
    open: fn(),
    project: "/test/workspace",
    snapshot: withPins([...NOTES, ...DOCS]),
  },
  component: NotesPage,
  decorators: [withPage, withDock],
  parameters: { layout: "fullscreen" },
  title: "Features/Notes/NotesPage",
} satisfies Meta<typeof NotesPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Notes and documents in one list, the most urgent first, with the kind filter above them. */
export const Default: Story = {};

/** The same in the dark. */
export const DefaultDark: Story = { ...Default, globals: { theme: "dark" } };

/** Notes as the main session writes them: a title then bullets, a title alone, and one dense line. */
export const ReadableNotes: Story = { args: { snapshot: withPins(READABLE) } };

/** The same in the dark. */
export const ReadableNotesDark: Story = { ...ReadableNotes, globals: { theme: "dark" } };

/** One note per state: open and folded, with a body, a command, links, or a title alone. */
export const NoteStates: Story = { args: { snapshot: withPins(STATES) } };

/** The same in the dark. */
export const NoteStatesDark: Story = { ...NoteStates, globals: { theme: "dark" } };

/** The edges: a very long title, an unbroken token, expired, close to expiry, many code spans, one just added. */
export const EdgeCases: Story = { args: { snapshot: withPins(EDGES) } };

/** The same in the dark. */
export const EdgeCasesDark: Story = { ...EdgeCases, globals: { theme: "dark" } };

/** A long list: every one shows, the page scrolls. */
export const Many: Story = { args: { snapshot: withPins(MANY) } };

/** The same in the dark. */
export const ManyDark: Story = { ...Many, globals: { theme: "dark" } };

/** What ended lately, unfolded under the open ones: why each ended, when, and Undo where it holds. */
export const Done: Story = {
  args: { snapshot: withPins(NOTES, ENDED) },
  play: async ({ canvasElement }) => {
    const toggle = await within(canvasElement).findByRole("button", { name: /^Done \d+$/u });
    await userEvent.click(toggle);
  },
};

/** The same in the dark. */
export const DoneDark: Story = { ...Done, globals: { theme: "dark" } };

/** Nothing pinned: the page says what will appear and where it comes from. */
export const Empty: Story = { args: { snapshot: withPins([], []) } };

/** The same in the dark. */
export const EmptyDark: Story = { ...Empty, globals: { theme: "dark" } };

/** The workspace hides its pins: the page says how to show them again. */
export const Off: Story = {
  args: { snapshot: snapshotOf({ ...fixture, sections: { ...fixture.sections, pins: false } }) },
};
