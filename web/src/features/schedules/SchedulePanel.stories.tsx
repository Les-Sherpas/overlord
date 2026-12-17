import {
  explained,
  SCHEDULE_ROLES,
  scheduleRun,
  userSchedule,
} from "@overlord/api/testing/schedules";
import type { ScheduleTableRow } from "@overlord/core/schedules/rows";
import { systemRow, userRow } from "@overlord/core/schedules/rows";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";
import { NEVER_ANSWERED, withPanel } from "../../../.storybook/app";
import { SchedulePanel } from "./SchedulePanel";

const NOW = 1_800_000_030_000;

const DIGEST = userSchedule({
  model: "mimic/claude-opus-5-5",
  name: "morning-digest",
  next_run: "2027-01-16T08:00:00Z",
  prompt:
    "Summarise yesterday's merged pull requests.\nGroup them by repository.\nLead with what needs a human.",
  runs: [
    scheduleRun({
      at: "2027-01-15T07:00:00Z",
      id: 3,
      session: "worker-3",
      ticket: "morning-digest-20270115-0800",
    }),
    scheduleRun({
      at: "2027-01-14T07:00:00Z",
      error: "no worker is free: 3 of 3 busy",
      id: 2,
      status: "failed",
    }),
  ],
  schedule: "0 8 * * 1-5",
  title: "Morning digest",
});

const ROWS: Record<string, ScheduleTableRow> = {
  proposal: userRow(
    userSchedule({
      enabled: false,
      name: "stale-branches",
      proposed_by: "worker-9",
      title: "Clean stale branches",
    }),
  ),
  system: systemRow({
    action: "backup.run",
    args: { keep: 7 },
    created: "2027-01-15T08:00:00Z",
    enabled: true,
    last_run: "2027-01-15T04:17:00Z",
    last_status: "error",
    name: "backup",
    next_run: "2027-01-16T04:17:00Z",
    schedule: "17 4 * * *",
    updated: "2027-01-15T08:00:00Z",
  }),
  user: userRow(DIGEST),
};

const MODELS = { models: ["mimic/claude-haiku-5-5", "mimic/claude-opus-5-5"], no_tool_choice: [] };

type Args = { readonly row: ScheduleTableRow | null; readonly editing: boolean };

/** The panel as the dock's tab body draws it: a 24rem column on the sidebar surface. */
function Panel({ row, editing }: Args) {
  return (
    <div className="flex h-[46rem] w-96 flex-col border border-border bg-sidebar">
      <SchedulePanel
        editing={editing}
        now={NOW}
        onClose={fn()}
        onEdit={fn()}
        onLeaveEdit={fn()}
        onSaved={fn()}
        ref={null}
        roles={[...SCHEDULE_ROLES]}
        row={row}
        settings={{
          search: { project: "/test/workspace", section: "automation" },
          to: "/settings",
        }}
        ticketLink={(slug) => ({ follow: fn(), href: `/tasks?task=${slug}` })}
      />
    </div>
  );
}

const meta = {
  args: { editing: false, row: ROWS.user ?? null },
  component: Panel,
  decorators: [withPanel],
  parameters: { api: { "GET /api/models": MODELS }, layout: "centered" },
  title: "Features/Schedules/SchedulePanel",
} satisfies Meta<typeof Panel>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A user schedule: when, what it does, its runs (one dispatched, one failed with its reason). */
export const User: Story = {};

/** An agent's proposal: paused until the user enables it. */
export const Proposal: Story = { args: { row: ROWS.proposal ?? null } };

/** A system row: read-only, with the way to Settings → Schedules. */
export const System: Story = { args: { row: ROWS.system ?? null } };

/** The form for a new schedule, blank. */
export const FormBlank: Story = { args: { row: null } };

/** Edit mode of a user schedule: its fields filled. */
export const FormEditing: Story = { args: { editing: true } };

async function fillForm(canvasElement: HTMLElement, when: string) {
  const canvas = within(canvasElement);
  await userEvent.type(canvas.getByLabelText("Title"), "Weekday digest");
  await userEvent.type(
    canvas.getByLabelText("Prompt"),
    "Summarise yesterday's merged pull requests.",
  );
  await userEvent.type(canvas.getByLabelText("When"), when);
  return canvas;
}

const EXPLAIN = "POST /api/schedules/explain";

/** The When text explained: the sentence, the cron and the next five runs; Save on. */
export const FormExplained: Story = {
  args: { row: null },
  parameters: {
    api: {
      "GET /api/models": MODELS,
      [EXPLAIN]: explained("0 9 * * 1-5", "at 09:00, Monday to Friday"),
    },
  },
  play: async ({ canvasElement }) => {
    const canvas = await fillForm(canvasElement, "every weekday at 9am");
    await userEvent.click(canvas.getByRole("button", { name: "Explain" }));
    await waitFor(() => expect(canvas.getByRole("button", { name: "Save" })).toBeEnabled());
  },
};

/** The reading in flight: "Reading…" in the button, the field still editable. */
export const FormExplaining: Story = {
  args: { row: null },
  parameters: { api: { "GET /api/models": MODELS, [EXPLAIN]: NEVER_ANSWERED } },
  play: async ({ canvasElement }) => {
    const canvas = await fillForm(canvasElement, "every weekday at 9am");
    await userEvent.click(canvas.getByRole("button", { name: "Explain" }));
  },
};

/** overlordd could not read the text: its refusal under the field. */
export const FormExplainError: Story = {
  args: { row: null },
  parameters: {
    api: {
      "GET /api/models": MODELS,
      [EXPLAIN]: { body: { error: "the model could not read that as a schedule" }, status: 409 },
    },
  },
  play: async ({ canvasElement }) => {
    const canvas = await fillForm(canvasElement, "whenever it feels right");
    await userEvent.click(canvas.getByRole("button", { name: "Explain" }));
    await canvas.findByRole("alert");
  },
};

/** The text changed after a reading: the preview dims and says to explain again; Save off. */
export const FormStalePreview: Story = {
  args: { row: null },
  parameters: {
    api: {
      "GET /api/models": MODELS,
      [EXPLAIN]: explained("0 9 * * 1-5", "at 09:00, Monday to Friday"),
    },
  },
  play: async ({ canvasElement }) => {
    const canvas = await fillForm(canvasElement, "every weekday at 9am");
    await userEvent.click(canvas.getByRole("button", { name: "Explain" }));
    await canvas.findByText("At 09:00, Monday to Friday");
    await userEvent.type(canvas.getByLabelText("When"), " and 5pm");
  },
};

/** Save refused: overlordd's words in a fault callout above the footer. */
export const FormSaveRefused: Story = {
  args: { row: null },
  parameters: {
    api: {
      "GET /api/models": MODELS,
      [EXPLAIN]: explained("0 9 * * 1-5", "at 09:00, Monday to Friday"),
      "POST /api/schedules": {
        body: { error: "a schedule named weekday-digest already exists" },
        status: 409,
      },
    },
  },
  play: async ({ canvasElement }) => {
    const canvas = await fillForm(canvasElement, "every weekday at 9am");
    await userEvent.click(canvas.getByRole("button", { name: "Explain" }));
    await waitFor(() => expect(canvas.getByRole("button", { name: "Save" })).toBeEnabled());
    await userEvent.click(canvas.getByRole("button", { name: "Save" }));
    await canvas.findByText("Not saved");
  },
};
