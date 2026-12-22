import type { Followup, TodoListed } from "@overlord/api/client/types.gen";
import { zTodos } from "@overlord/api/client/zod.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import {
  COMMITMENT,
  CREATE,
  DECISION,
  followup,
  NO_EVENT,
  OWN_COMMITMENT,
  UPDATE,
} from "@overlord/api/testing/followups";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { FollowupList } from "./FollowupList";

const [FIRST] = zTodos.parse(fixture.todos);
if (FIRST === undefined) {
  throw new Error("the snapshot fixture lists no todo");
}
const TODO: TodoListed = FIRST;

/** The change the update proposes, its event found by a scout. */
const FOUND = followup({
  ...UPDATE,
  current: {
    end: "2026-12-03T11:00:00+01:00",
    link: "https://calendar.google.com/event?eid=ev1",
    location: "Cabinet Dupont",
    start: "2026-12-03T10:00:00+01:00",
    title: "Dentist",
  },
  event_id: "ev1",
  id: 8,
  state: "ready",
});

const DELETE = followup({
  calendar: {
    calendar: "work",
    event: NO_EVENT,
    match: { start: "2026-12-05T09:30:00+01:00", title: "Weekly sync" },
    op: "delete",
  },
  current: {
    attendees: ["marina@example.com", "bob@example.com"],
    end: "2026-12-05T10:00:00+01:00",
    start: "2026-12-05T09:30:00+01:00",
    title: "Weekly sync",
  },
  event_id: "ev2",
  id: 9,
  kind: "calendar",
  state: "ready",
});

const DRAFTED = {
  followup: { ...DECISION, answer: "yes", draft: "Yes, I'll look at #4650 this afternoon." },
  target: { channel: "slack", msg_id: "C1/1700.1", recipient: "Bob Chen" },
};

function todo(...followups: Followup[]): { readonly todo: TodoListed } {
  return { todo: { ...TODO, followups } };
}

const meta = {
  component: FollowupList,
  decorators: [
    withPanel,
    (Story) => (
      <div className="w-full max-w-[26rem] p-4 text-sm">
        <Story />
      </div>
    ),
  ],
  parameters: { docs: { story: { inline: false } } },
  title: "Organisms/Inbox/FollowupList",
} satisfies Meta<typeof FollowupList>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One of each kind, open: a decision's Yes / No, a commitment's Accept / Refuse, a calendar change's one button. */
export const Open: Story = { args: todo(DECISION, COMMITMENT, CREATE, { ...UPDATE, id: 10 }) };

/** The same in the dark. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };

/** On a phone: the buttons wrap under their question. */
export const OpenPhone: Story = { ...Open, globals: { viewport: { value: "mobile1" } } };

/** Settled and in flight: an answer sent, an event created with its link, a scout looking, a failed lookup. */
export const Outcomes: Story = {
  args: todo(
    { ...DECISION, answer: "yes", state: "done" },
    followup({
      ...CREATE,
      id: 11,
      result: { link: "https://calendar.google.com/e1" },
      state: "done",
    }),
    followup({
      ...UPDATE,
      dispatched_ts: Date.now() / 1000,
      id: 12,
      scout: "Owl",
      state: "looking",
    }),
    followup({
      ...UPDATE,
      error: "No event on your personal calendar matches “Dentist” on Dec 3.",
      id: 13,
      state: "failed",
    }),
  ),
};

export const OutcomesDark: Story = { ...Outcomes, globals: { theme: "dark" } };

/** Yes drafts the answer in the user's voice; they check it, edits it, and sends it, to whom and where it says. */
export const AnswerDraft: Story = {
  args: todo(DECISION),
  parameters: { api: { [`POST /api/followups/${DECISION.id}/draft`]: DRAFTED } },
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Yes" }));
    const dialog = within(document.body).getByRole("dialog");
    await within(dialog).findByRole("textbox");
    await waitFor(() => expect(dialog).toBeVisible());
  },
};

export const AnswerDraftDark: Story = { ...AnswerDraft, globals: { theme: "dark" } };

/** On a phone, the dialog takes the screen. */
export const AnswerDraftPhone: Story = {
  ...AnswerDraft,
  globals: { viewport: { value: "mobile1" } },
};

/** Refuse asks why first, in the user's words, before drafting the refusal. */
export const RefuseReason: Story = {
  args: todo(COMMITMENT),
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Refuse…" }));
    await waitFor(() => expect(within(document.body).getByRole("dialog")).toBeVisible());
  },
};

/** Create: the new event, the calendar it goes to, and whether the guests get Google's invitation. */
export const CreateConfirm: Story = {
  args: todo(CREATE),
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Create event…" }));
    await waitFor(() => expect(within(document.body).getByRole("dialog")).toBeVisible());
  },
};

export const CreateConfirmDark: Story = { ...CreateConfirm, globals: { theme: "dark" } };

/** An older create order has not reported back; review the event before ordering it again. */
export const RetryCreate: Story = {
  args: todo({ ...CREATE, dispatched_ts: Date.now() / 1000 - 601, state: "sending" }),
  parameters: {
    api: {
      [`POST /api/followups/${CREATE.id}/apply`]: {
        ...CREATE,
        dispatched_ts: Date.now() / 1000,
        state: "sending",
      },
    },
  },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      within(canvasElement).getByRole("button", { name: "Create event again" }),
    );
    const dialog = within(await within(document.body).findByRole("dialog"));
    await expect(dialog.getByText("Sync on PR #4650")).toBeVisible();
    await expect(dialog.getByRole("button", { name: "Create event" })).toBeEnabled();
  },
};

/** A done reply has gone out for delivery; show progress rather than another send action. */
export const SendingDone: Story = {
  args: {
    todo: {
      ...TODO,
      commitment: "asked",
      followups: [
        { ...COMMITMENT, answer: "yes", state: "done" },
        followup({ id: 8, kind: "done", state: "sending" }),
      ],
      state: "done",
    },
  },
};

/** Update, the event found: each field that changes, as it is and as it will be. */
export const UpdateDiff: Story = {
  args: todo(FOUND),
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Update event…" }));
    await waitFor(() => expect(within(document.body).getByRole("dialog")).toBeVisible());
  },
};

export const UpdateDiffDark: Story = { ...UpdateDiff, globals: { theme: "dark" } };

/** A commitment the user made themself, done at once: the panel says to whom and when, nothing else to answer. */
export const Made: Story = { args: todo(OWN_COMMITMENT) };

/** The same in the dark. */
export const MadeDark: Story = { ...Made, globals: { theme: "dark" } };

/** On a phone. */
export const MadePhone: Story = { ...Made, globals: { viewport: { value: "mobile1" } } };

/** A committed todo now done: the panel offers to tell its person so. */
export const TellDone: Story = {
  args: { todo: { ...TODO, state: "done", commitment: "asked", followups: [COMMITMENT] } },
  parameters: { api: { [`POST /api/followups/${COMMITMENT.id}/draft`]: DRAFTED } },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      within(canvasElement).getByRole("button", { name: "Tell them it's done…" }),
    );
    await waitFor(() => expect(within(document.body).getByRole("dialog")).toBeVisible());
  },
};

/** The same in the dark. */
export const TellDoneDark: Story = { ...TellDone, globals: { theme: "dark" } };

/** On a phone. */
export const TellDonePhone: Story = { ...TellDone, globals: { viewport: { value: "mobile1" } } };

/** Delete: the event that goes, in the destructive tone. */
export const DeleteConfirm: Story = {
  args: todo(DELETE),
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Delete event…" }));
    await waitFor(() => expect(within(document.body).getByRole("dialog")).toBeVisible());
  },
};

export const DeleteConfirmDark: Story = { ...DeleteConfirm, globals: { theme: "dark" } };
