import type { Meta, StoryObj } from "@storybook/react-vite";
import { NOW } from "../../../.storybook/app";
import { STORY_PROJECT, withDock } from "../../../.storybook/dock";
import { withReading } from "../../../.storybook/frame";
import { LensMessage } from "./LensMessage";

type Ask = {
  readonly state: "open" | "answered";
  readonly choice: string | null;
};

const DECISION_ACTIONS = [
  { danger: false, default: true, id: "ship", label: "Ship it" },
  { danger: false, default: false, id: "wait", label: "Wait" },
  { danger: true, default: false, id: "drop", label: "Drop it" },
];

const DECISION_HTML =
  "<p><strong>Ship the 0.9.2 release?</strong></p><p>Both reviews are in and CI is green on <code>dev</code>.</p><ul><li>Two migrations, both additive</li><li>No change to the public API</li></ul>";

const STATUS_HTML =
  "<p>3 of 5 checks passed</p><ul><li>build: passed</li><li>lint: passed</li><li>unit: passed</li><li>e2e: running</li><li>deploy: waiting</li></ul>";

/** A `card` template's output with long items, as overlordd renders it: every row wraps, the frame holds it all. */
const LONG_CARD_HTML =
  '<section class="ov-section"><p>Three proposals for the <strong>tasks graph</strong>, recalled from <em>earlier tickets</em>; <code>B2</code> was chosen.</p><p>Each was scored on readability, motion and how well it scales past forty tasks on one screen.</p><ul class="ov-list"><li class="ov-row"><span class="ov-row-title ov-row-prose">B2 · Obsidian-style graph, 27/40, <strong>chosen and built</strong>: a live force simulation of dots, colour = state, size = open pull requests, edges = dependencies, hover shows the title and a click opens the ticket.</span></li><li class="ov-row"><span class="ov-row-title ov-row-prose">A1 · Swimlanes by repository, 22/40: <em>clear for few tasks</em>, crowded past twenty, and dependencies across lanes turn into long crossing lines.</span></li><li class="ov-row"><span class="ov-row-title ov-row-prose">C3 · Timeline with <code>depends</code> arrows, 19/40: honest about order but hides what runs in parallel.</span></li></ul><p class="ov-label">Recalled 2026-12-19</p></section>';

/** A lens as `GET /api/lenses/{id}` answers it. */
function read(id: string, title: string, html: string, ask: Ask | null) {
  return {
    "GET /api/lenses/release": {
      actions: ask === null ? [] : DECISION_ACTIONS,
      ask: ask === null ? null : { id, note: null, row: 7, ...ask },
      html,
      id,
      placement: "chat",
      script: null,
      session: "Ann",
      set_by: "Ann",
      set_ts: 1,
      created_ts: 1,
      template: null,
      title,
    },
  };
}

const meta = {
  args: {
    entry: {
      at: NOW,
      call: { id: "toolu_1", name: "mcp__overlord_lens_set" },
      id: "e1",
      key: `assistant:${NOW}`,
      lens: { id: "release", title: "Release 0.9.2" },
      role: "lens",
      text: "Release 0.9.2",
      ts: null,
    },
    project: STORY_PROJECT,
    revised: false,
    session: "Ann",
  },
  component: LensMessage,
  decorators: [withDock, withReading("wide", "flex flex-col")],
  parameters: {
    api: read("release", "Release 0.9.2", DECISION_HTML, { choice: null, state: "open" }),
  },
  title: "Organisms/Chat/LensMessage",
} satisfies Meta<typeof LensMessage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A decision lens: the title as a quiet line, the lens in the flow on the chat's theme, then its three live buttons. */
export const Decision: Story = {};

/** The same in the dark. */
export const DecisionDark: Story = { globals: { theme: "dark" } };

/** A status lens: no buttons, the lens alone. */
export const Status: Story = {
  parameters: { api: read("release", "Release 0.9.2", STATUS_HTML, null) },
};

/** The same in the dark. */
export const StatusDark: Story = { ...Status, globals: { theme: "dark" } };

/** A card lens with long items: rows wrap to as many lines as they need, the frame is as tall as its content. */
export const LongCard: Story = {
  parameters: { api: read("release", "Tasks graph proposals", LONG_CARD_HTML, null) },
};

/** The same in the dark. */
export const LongCardDark: Story = { ...LongCard, globals: { theme: "dark" } };

/** Answered: the buttons stay, disabled, and the chosen one is marked. */
export const Answered: Story = {
  parameters: {
    api: read("release", "Release 0.9.2", DECISION_HTML, {
      choice: "ship",
      state: "answered",
    }),
  },
};

/** The same in the dark. */
export const AnsweredDark: Story = { ...Answered, globals: { theme: "dark" } };

/** An earlier entry of the same lens id: its title and a Replaced tag, the newer entry holds the lens. */
export const Replaced: Story = { args: { revised: true } };
