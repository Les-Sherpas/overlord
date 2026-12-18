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
