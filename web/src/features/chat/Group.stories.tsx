import type { TranscriptEntry } from "@overlord/api/events";
import { drawnRows, groupRows, initial, type ToolGroup } from "@overlord/core/chat/fold";
import { OpenRowsContext, openRows } from "@overlord/core/chat/openRows";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor } from "storybook/test";
import { NOW } from "../../../.storybook/app";
import { Group } from "./Group";

const KEY = `assistant:${NOW}`;

function tool(id: string, name: string, line: string, at: number): TranscriptEntry {
  return { at, call: { id, name }, id: "e1", key: KEY, role: "tool", text: line, ts: null };
}

function result(id: string, name: string, text: string, at: number): TranscriptEntry {
  return {
    at,
    call: { id, name },
    error: false,
    id: `r-${id}`,
    key: `toolResult:${at}:${id}`,
    role: "result",
    text,
    ts: null,
  };
}

/** The run of thinking and calls before the session's reply, folded by the chat's own fold. */
function groupOf(entries: readonly TranscriptEntry[], live: boolean): ToolGroup {
  const first = groupRows(drawnRows(initial(entries)), live).find((row) => row.kind === "group");
  if (first === undefined || first.kind !== "group") {
    throw new Error("these entries fold into no group");
  }
  return first;
}

/** The line a running turn draws before its first thinking or call. */
function waitingGroup(startedAt: number): ToolGroup {
  const [line] = groupRows(drawnRows(initial([])), true, startedAt);
  if (line === undefined || line.kind !== "group") {
    throw new Error("a busy empty turn draws no Working line");
  }
  return line;
}

const RUN: readonly TranscriptEntry[] = [
  { at: NOW, id: "e1", key: KEY, role: "thinking", text: "Rebase first, then the gate.", ts: null },
  tool("c1", "bash", "bash: git rebase origin/main", NOW),
  tool("c2", "read", "read: web/e2e/chat.spec.ts", NOW),
  tool("c3", "bash", "bash: bun run check", NOW),
  result("c1", "bash", "Successfully rebased and updated refs/heads/feat/inline-ask.", NOW + 2_000),
  result("c2", "read", 'import { expect, test } from "@playwright/test";', NOW + 2_500),
  result("c3", "bash", "check=0", NOW + 134_000),
];

const meta = {
  args: { group: groupOf(RUN, false) },
  component: Group,
  decorators: [
    (Story) => (
      <div className="reading w-[min(40rem,90vw)]">
        <Story />
      </div>
    ),
  ],
  title: "Features/Chat/Group",
} satisfies Meta<typeof Group>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Folded to one line: how long it worked, and with what. */
export const Folded: Story = {};

/** Every level open, as the chat's Details switch draws them. */
const DETAILS: Story["decorators"] = [
  (Story) => (
    <OpenRowsContext.Provider value={openRows(true)}>
      <Story />
    </OpenRowsContext.Provider>
  ),
];

export const Open: Story = { decorators: DETAILS };

/** The turn is still running: this group is its tail. */
export const Live: Story = { args: { group: groupOf(RUN.slice(0, 4), true) }, decorators: DETAILS };

/**
 * The turn started and the model has said nothing yet: the line stands alone, its time counting up from the turn's
 * start (four seconds before the story opened).
 */
export const Waiting: Story = {
  args: { group: waitingGroup(Date.now() - 4_000) },
};

/** One call failed: the line says so, and once the group opens the failed call is open. */
export const Failed: Story = {
  args: {
    group: groupOf(
      [
        ...RUN.slice(0, 6),
        {
          ...result(
            "c3",
            "bash",
            "error TS2379: Argument of type … is not assignable",
            NOW + 40_000,
          ),
          error: true,
        },
      ],
      false,
    ),
  },
  play: async ({ canvas }) => {
    await userEvent.click(canvas.getByRole("button", { name: /^Worked for/u }));
    // A failed call opens by itself: its result is in view without a second click.
    await waitFor(() => expect(canvas.getByText(/error TS2379/u)).toBeVisible());
  },
};
