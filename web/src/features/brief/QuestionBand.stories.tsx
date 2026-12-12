import { zTodos } from "@overlord/api/client/zod.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { todosPage } from "@overlord/api/testing/todos";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { DockHost, withDock } from "../../../.storybook/dock";

const MINUTE = 60_000;

/** A question form whose prose is `text`: the dialog answers it. */
const form = (text: string) => `<form><p>${text}</p><label>Note <input name="a"></label></form>`;

/** A plain two-choice form: one tap answers it. */
const choice = (text: string) =>
  `<form><p>${text}</p><fieldset><legend>Go</legend><label><input type="radio" name="go" value="yes" checked> Yes</label>` +
  '<label><input type="radio" name="go" value="no"> No</label></fieldset></form>';

const QUESTIONS = [
  "Billing v2 is merged. Deploy it to production now, or wait for the evening window?",
  "Stripe's test key expired. Paste the new one so the checkout suite can run again?",
  "The Lyon offsite venue wants a deposit by Friday. Book it, or keep looking?",
  "Two tickets touch the same migration. Merge #687 first, or hold both?",
  "The nightly backup took 3h40, twice its usual time. Investigate now or tomorrow?",
  "Paul asked for read access to the staging logs. Grant it?",
];

const LONG =
  "The reviewer flagged that the session host restarts every worker when one crashes, which drops the queued prompts of the " +
  "other sessions too; should I rewrite the supervisor so it restarts only the crashed worker, or keep the current behaviour " +
  "and document it, given that the rewrite touches the scheduler, the notice queue and the panel's status stream?";

/** `n` of the main session's questions, the oldest first, from `oldest` minutes ago up to a few minutes ago. */
function asks(
  n: number,
  oldest = 300,
  text = (i: number): string => QUESTIONS[i % QUESTIONS.length] ?? "",
) {
  return Array.from({ length: n }, (_, i) => ({
    created: new Date(Date.now() - (oldest - (oldest / Math.max(n, 1)) * i) * MINUTE).toISOString(),
    html: i % 3 === 1 ? choice(text(i)) : form(text(i)),
    id: 100 + i,
    session: "Lead",
  }));
}

function api(list: readonly unknown[]) {
  return {
    "GET /api/snapshot": { ...fixture, asks: list },
    "GET /api/todos": todosPage(zTodos.parse(fixture.todos), {
      band: "needs,hand,later",
      limit: "6",
      sort: "level,-age",
    }),
  };
}

const meta = {
  component: DockHost,
  decorators: [withDock],
  parameters: { layout: "fullscreen" },
  title: "Features/Brief/QuestionBand",
} satisfies Meta<typeof DockHost>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One question. */
export const One: Story = { parameters: { api: api(asks(1, 180)) } };

/** Two questions, one a tap away. */
export const Two: Story = { parameters: { api: api(asks(2, 180)) } };

/** Two questions in the dark theme. */
export const TwoDark: Story = { ...Two, globals: { theme: "dark" } };

/** Six questions. */
export const Six: Story = { parameters: { api: api(asks(6, 600)) } };

/** Twenty questions, the oldest weeks old. */
export const Twenty: Story = { parameters: { api: api(asks(20, 60 * 24 * 30)) } };

/** Twenty questions in the dark theme: the list scrolls inside the card, "N more" under it. */
export const TwentyDark: Story = { ...Twenty, globals: { theme: "dark" } };

/** Questions whose text runs long. */
export const Long: Story = { parameters: { api: api(asks(2, 90, () => LONG)) } };

/** One question waiting for days. */
export const Old: Story = { parameters: { api: api(asks(1, 60 * 24 * 9)) } };
