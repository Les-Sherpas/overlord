import type { QuestionState, Question as QuestionT } from "@overlord/api/client/types.gen";
import { lensQuery } from "@overlord/api/lenses/query";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import type React from "react";
import { Button } from "@/components/atoms/Button";
import { LiveLensFrame } from "@/features/lenses/LiveLensFrame";
import { CHOICE_Q, GO_Q, questionLens } from "@/features/questions/fixtures";
import { NOW } from "../../../.storybook/app";
import { STORY_PROJECT, withDock } from "../../../.storybook/dock";
import { withReading } from "../../../.storybook/frame";
import { LensMessage } from "./LensMessage";

const STATUS_HTML =
  "<p>3 of 5 checks passed</p><ul><li>build: passed</li><li>lint: passed</li><li>unit: passed</li><li>e2e: running</li><li>deploy: waiting</li></ul>";

/** A `card` template's output with long items, as overlordd renders it: every row wraps, the frame holds it all. */
const LONG_CARD_HTML =
  '<section class="ov-section"><p>Three proposals for the <strong>tasks graph</strong>, recalled from <em>earlier tickets</em>; <code>B2</code> was chosen.</p><p>Each was scored on readability, motion and how well it scales past forty tasks on one screen.</p><ul class="ov-list"><li class="ov-row"><span class="ov-row-title ov-row-prose">B2 · Obsidian-style graph, 27/40, <strong>chosen and built</strong>: a live force simulation of dots, colour = state, size = open pull requests, edges = dependencies, hover shows the title and a click opens the ticket.</span></li><li class="ov-row"><span class="ov-row-title ov-row-prose">A1 · Swimlanes by repository, 22/40: <em>clear for few tasks</em>, crowded past twenty, and dependencies across lanes turn into long crossing lines.</span></li><li class="ov-row"><span class="ov-row-title ov-row-prose">C3 · Timeline with <code>depends</code> arrows, 19/40: honest about order but hides what runs in parallel.</span></li></ul><p class="ov-label">Recalled 2026-12-19</p></section>';

/** An informational lens as `GET /api/lenses/{id}` answers it: HTML in the frame, no question. */
function read(id: string, title: string, html: string, actions: readonly object[] = []) {
  return {
    "GET /api/lenses/release": {
      created_ts: 1,
      html,
      id,
      placement: "chat",
      actions,
      question: null,
      script: null,
      session: "Ann",
      set_by: "Ann",
      set_ts: 1,
      template: null,
      title,
    },
  };
}

/** A question lens as `GET /api/lenses/{id}` answers it, its id "release" so the entry below reads it. */
function asked(
  question: QuestionT,
  state: QuestionState = "open",
  answer: Record<string, unknown> | null = null,
  urgent: string | null = null,
) {
  const lens = questionLens({ ...question, id: "release" }, 7, { answer, state, urgent });
  return { "GET /api/lenses/release": { ...lens, session: "Ann" } };
}

const meta = {
  args: {
    entry: {
      at: NOW,
      call: { id: "toolu_1", name: "mcp__overlord_question" },
      id: "e1",
      key: `assistant:${NOW}`,
      lens: { id: "release", title: GO_Q.title },
      role: "lens",
      text: GO_Q.title,
      ts: null,
    },
    project: STORY_PROJECT,
    revised: false,
    session: "Ann",
  },
  component: LensMessage,
  decorators: [withDock, withReading("wide", "flex flex-col")],
  parameters: { api: asked(GO_Q) },
  title: "Organisms/Chat/LensMessage",
} satisfies Meta<typeof LensMessage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A go question in the chat: the title as a quiet line, then the native card in the flow, Go and Not now live. */
export const Question: Story = {};

/** The same in the dark. */
export const QuestionDark: Story = { globals: { theme: "dark" } };

/** A choice question: options with reasons, the recommended one preselected. */
export const Choice: Story = { parameters: { api: asked(CHOICE_Q) } };

/** An urgent question: the reason in a danger box over the card. */
export const Urgent: Story = {
  parameters: { api: asked(GO_Q, "open", null, "The release window closes at 18:00.") },
};

/** Answered: the card stays, its controls disabled, and it says what was sent. */
export const Answered: Story = {
  parameters: { api: asked(GO_Q, "answered", { action: "go", note: "after lunch" }) },
};

/** The same in the dark. */
export const AnsweredDark: Story = { ...Answered, globals: { theme: "dark" } };

/** Dismissed without an answer. */
export const Dismissed: Story = { parameters: { api: asked(GO_Q, "dismissed") } };

/** Withdrawn by the asker. */
export const Withdrawn: Story = { parameters: { api: asked(GO_Q, "superseded") } };

/** A status lens: no question, the lens alone in its frame. */
export const Status: Story = {
  parameters: { api: read("release", "Release 0.9.2", STATUS_HTML) },
};

/** The same in the dark. */
export const StatusDark: Story = { ...Status, globals: { theme: "dark" } };

/** A histogram lens with its controls: a radio group, a select, a checkbox, a slider and two buttons under the frame. */
export const Controls: Story = {
  parameters: {
    api: {
      ...read("release", "Deploys per day", STATUS_HTML, [
        {
          id: "view",
          kind: "radio",
          label: "View",
          options: [
            { id: "bars", label: "Bars" },
            { id: "line", label: "Line" },
          ],
          value: null,
        },
        {
          id: "range",
          kind: "select",
          label: "Range",
          options: [
            { id: "7d", label: "7 days" },
            { id: "30d", label: "30 days" },
          ],
          value: "30d",
        },
        { checked: false, id: "log", kind: "checkbox", label: "Log scale" },
        { id: "bins", kind: "slider", label: "Bins", max: 50, min: 5, step: 5, value: 20 },
        { default: true, id: "apply", kind: "button", label: "Apply" },
        { danger: true, id: "reset", kind: "button", label: "Reset" },
      ]),
      "POST /api/lenses/release/act": { sent_to: "Ann" },
    },
  },
};

/** The same in the dark. */
export const ControlsDark: Story = { ...Controls, globals: { theme: "dark" } };

/** A card lens with long items: rows wrap to as many lines as they need, the frame is as tall as its content. */
export const LongCard: Story = {
  parameters: { api: read("release", "Tasks graph proposals", LONG_CARD_HTML) },
};

/** The same in the dark. */
export const LongCardDark: Story = { ...LongCard, globals: { theme: "dark" } };

/** The older entry keeps its title even after the newer lens is in the workspace cache. */
export const Replaced: Story = {
  args: { revised: true },
  parameters: {
    seed: (client: QueryClient) => {
      client.setQueryData(
        lensQuery(STORY_PROJECT, "release").queryKey,
        questionLens({ ...GO_Q, id: "release", title: "Release shipped" }, 7),
      );
    },
  },
};

/** The first read fails, then Retry restores the live lens in both the chat and its pin. */
export const ReadRetry: Story = {
  parameters: {
    api: () => {
      let failed = false;
      const lens = read("release", "Release 0.9.2", STATUS_HTML)["GET /api/lenses/release"];
      return {
        "GET /api/lenses/release": () => {
          if (!failed) {
            failed = true;
            return Response.json({ error: "temporarily unavailable" }, { status: 503 });
          }
          return Response.json(lens);
        },
      };
    },
  },
  render: (args) => (
    <div className="flex flex-col gap-6">
      <LensMessage {...args} />
      <section aria-label="Pinned lens">
        <LiveLensFrame host="pin" id={args.entry.lens.id} project={args.project} />
      </section>
    </div>
  ),
};

const CONFIRM_HTML =
  "<button class=\"ov-button\" onclick=\"window.overlord.call('PUT', '/api/lens-demo', { choice: 'saved' })\">Save draft</button>";

function LensRevision(args: React.ComponentProps<typeof LensMessage>) {
  const client = useQueryClient();
  return (
    <div className="flex flex-col gap-4">
      <Button
        className="self-start"
        onClick={() =>
          client.setQueryData(lensQuery(args.project, args.entry.lens.id).queryKey, (lens) =>
            lens == null ? lens : { ...lens, html: "<p>Revised release plan</p>" },
          )
        }
        size="inline"
        variant="outline"
      >
        Replace lens
      </Button>
      <LensMessage {...args} />
    </div>
  );
}

/** Requests waiting for approval belong to the old document and vanish when the lens redraws. */
export const RetiredConfirmation: Story = {
  parameters: {
    api: {
      ...read("release", "Release 0.9.2", CONFIRM_HTML),
      "PUT /api/lens-demo": { ok: true },
    },
  },
  render: (args) => <LensRevision {...args} />,
};

/** A diagram as an agent draws one: an SVG scaled to the chat's width, nothing in it scrolls. */
const DIAGRAM_HTML =
  '<section class="ov-section"><svg viewBox="0 0 1420 600" width="100%" role="img" aria-label="Pipeline"><g><rect x="10" y="20" width="230" height="46" rx="8" fill="var(--card)" stroke="var(--border)"/><text x="20" y="40" fill="var(--foreground)">Recorder</text></g><g><rect x="500" y="260" width="230" height="46" rx="8" fill="var(--card)" stroke="var(--border)"/><text x="510" y="280" fill="var(--foreground)">Transcriber</text></g><g><rect x="1100" y="520" width="230" height="46" rx="8" fill="var(--card)" stroke="var(--border)"/><text x="1110" y="540" fill="var(--foreground)">Store</text></g></svg></section>';

/** A table wider than the chat: the frame scrolls it sideways, as a normal nested scroller. */
const WIDE_TABLE_HTML = `<table><tr>${Array.from({ length: 14 }, (_, i) => `<th>Column ${i + 1} header</th>`).join("")}</tr><tr>${Array.from({ length: 14 }, (_, i) => `<td>Row value ${i + 1}</td>`).join("")}</tr></table>`;

/** The chat's transcript, short enough to scroll: filler rows around the lens (`scripts/lens-scroll.ts` wheels over it). */
function InLog(args: React.ComponentProps<typeof LensMessage>) {
  const filler = (key: string) =>
    ["a", "b", "c", "d", "e", "f"].map((row) => (
      <p className="py-6" key={`${key}-${row}`}>
        Earlier in the conversation, row {row}.
      </p>
    ));
  return (
    <div
      className="flex h-[420px] flex-col overflow-y-auto overscroll-none"
      role="log"
      style={{ width: "100%" }}
    >
      {filler("before")}
      <LensMessage {...args} />
      {filler("after")}
    </div>
  );
}

/** A diagram lens inside a scrolling log: the wheel and a swipe over the frame scroll the log. */
export const DiagramInLog: Story = {
  parameters: { api: read("release", "Pipeline", DIAGRAM_HTML) },
  render: (args) => <InLog {...args} />,
};

/** A wide table lens inside a scrolling log: sideways it scrolls the table, up and down it scrolls the log. */
export const WideTableInLog: Story = {
  parameters: { api: read("release", "Wide table", WIDE_TABLE_HTML) },
  render: (args) => <InLog {...args} />,
};

/** A diagram in a kit card body, which sets `overscroll-behavior: contain`: the gesture would end in the frame. */
export const ContainedDiagramInLog: Story = {
  parameters: {
    api: read(
      "release",
      "Contained diagram",
      `<div class="ov-card-body" style="padding:0;overflow-y:auto">${DIAGRAM_HTML}</div>`,
    ),
  },
  render: (args) => <InLog {...args} />,
};
