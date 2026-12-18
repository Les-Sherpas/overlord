import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { createRef } from "react";
import { expect, fn, userEvent, within } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { HISTORY, NO_HISTORY, rowOf, SNAPSHOT } from "./fixtures";
import { TicketPanel } from "./TicketPanel";

/** The fixture's own clock, so every "ago" is stable. */
const NOW = 1_800_000_020_000;

/** `fix-login`'s row with its watcher state patched; null clears the state. */
function rowWith(state: Record<string, unknown> | null) {
  const subjects = fixture.table.subjects.map((s) =>
    s.slug === "fix-login" && s.watcher !== undefined
      ? {
          ...s,
          watcher: {
            ...s.watcher,
            state: state === null ? null : { ...s.watcher.state, ...state },
          },
        }
      : s,
  );
  return rowOf("fix-login", snapshotOf({ ...fixture, table: { ...fixture.table, subjects } }));
}

const meta = {
  args: {
    asks: SNAPSHOT.asks,
    chatLink: { follow: fn(), href: "#" },
    now: NOW,
    onClose: fn(),
    progress: true,
    ref: createRef<HTMLElement>(),
    row: rowOf("fix-login"),
    ticketLink: () => ({ follow: fn(), href: "#" }),
  },
  component: TicketPanel,
  decorators: [
    withPanel,
    (Story) => (
      <div className="flex h-[44rem] w-[28rem] flex-col overflow-hidden rounded-md border bg-card">
        <Story />
      </div>
    ),
  ],
  parameters: {
    api: {
      "GET /api/tickets/cache-bust/history": NO_HISTORY,
      "GET /api/tickets/docs-sweep/history": NO_HISTORY,
      "GET /api/tickets/fix-login/history": HISTORY,
      "GET /api/tickets/tidy-logs/history": NO_HISTORY,
    },
  },
  title: "Organisms/Sessions/TicketPanel",
} satisfies Meta<typeof TicketPanel>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A ticket at work: its state, progress, note, links and history. */
export const Default: Story = {};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** A waiting state: before → now, then what it waits on, after the colon. */
export const Waiting: Story = {
  args: {
    row: rowWith({
      current_status: "waiting",
      previous_status: "testing",
      waiting_on: "CI on vigie PRs",
    }),
  },
};

/** A blocked state with no reason stored says so. */
export const Blocked: Story = {
  args: {
    row: rowWith({ current_status: "blocked", previous_status: "implementing", waiting_on: "" }),
  },
};

/** No state before: only the current tag. */
export const NoPreviousState: Story = { args: { row: rowWith({ previous_status: "" }) } };

/** A reason longer than the line is cut, the whole of it in the tooltip. */
export const LongReason: Story = {
  args: {
    row: rowWith({
      current_status: "waiting",
      waiting_on:
        "the merge call for slot #7 once the base frees and the base turns green again, then CI on every Vigie pull request",
    }),
  },
};

/** A dense one-paragraph note, as sessions wrote them. */
export const DenseNote: Story = {
  args: {
    row: rowWith({
      summary:
        "Cutover prep done earlier; C1 PRs handled (#157 merged, #593 rebased/force-pushed). #593's merge call was briefly re-called then revoked, and the orchestrator clarified the base moved.",
    }),
  },
};

/** A structured note: headline, bullets, code, a link and a hash with no break point. */
export const StructuredNote: Story = {
  args: {
    row: rowWith({
      summary:
        "## Woodpecker cutover prepared\n\n- **State**: #157 merged, #593 rebased and force-pushed.\n- **Verified**: `just check` green on `4f9c2d1a7b3e`.\n\n```sh\njust web-gate\n```\n\nhttps://example.com/a/very/long/url/with/no/break/points/at/all/0123456789abcdef0123456789abcdef",
    }),
  },
};

/** An empty note leaves no gap. */
export const EmptyNote: Story = { args: { row: rowWith({ summary: "" }) } };

/** High confidence: a narrow band around the progress. */
export const HighConfidence: Story = {
  args: {
    row: rowWith({
      confidence: { reason: "The turns name the file and the failing test.", value: 0.95 },
      progress: 0.6,
    }),
  },
};

/** Low confidence: a wide band; the info icon opens from the keyboard with its reason. */
export const LowConfidence: Story = {
  args: {
    row: rowWith({
      confidence: { reason: "The turns say little about what is left.", value: 0.25 },
      progress: 0.5,
    }),
  },
  play: async ({ canvasElement }) => {
    within(canvasElement).getByRole("button", { name: "Why this confidence" }).focus();
    await userEvent.keyboard("{Enter}");
    await expect(
      await within(document.body).findByText(/say little about what is left/u),
    ).toBeTruthy();
  },
};

/** The `panel.section.progress` flag off: no Progress fact. */
export const ProgressOff: Story = { args: { progress: false } };

/** The watcher's last error, as a danger card. */
export const WithError: Story = {
  args: { row: rowOf("cache-bust") },
  play: async ({ canvasElement }) => {
    await expect((await within(canvasElement).findByRole("alert")).textContent).toContain(
      "429 overloaded",
    );
  },
};

/** A ticket whose watcher has no state yet. */
export const NoState: Story = { args: { row: rowWith(null) } };

/** A ticket nobody works yet: no session, no chat link. */
export const NoSession: Story = { args: { chatLink: null, row: rowOf("docs-sweep") } };

/** A closed ticket: its word instead of an activity. */
export const Closed: Story = { args: { row: rowOf("tidy-logs") } };
