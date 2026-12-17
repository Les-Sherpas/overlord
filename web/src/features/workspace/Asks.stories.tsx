import type { AskJson } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPanel } from "../../../.storybook/app";
import { Asks } from "./Asks";

const ago = (minutes: number) =>
  new Date(Date.parse("2026-11-27T09:00:00Z") - minutes * 60_000).toISOString();

const ask = (id: number, session: string, question: string, minutes: number): AskJson => ({
  session,
  call: null,
  created: ago(minutes),
  html: `<form><p>${question}</p><label><input type="radio" name="go" value="yes" checked> Yes</label><label><input type="radio" name="go" value="no"> No</label></form>`,
  id,
  slug: null,
  urgent: null,
});

const meta = {
  args: {
    asks: [
      ask(1, "Leda", "Merge #588 now, before the release cut?", 42),
      ask(2, "GrumpyCarson", "Open a ticket for the flaky e2e test?", 7),
    ],
    shortcut: true,
  },
  component: Asks,
  decorators: [withPanel],
  title: "Features/Workspace/Asks",
} satisfies Meta<typeof Asks>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Two asks, oldest first: its Answer is the page's filled button, and names the A key. */
export const Two: Story = {};

export const One: Story = { args: { asks: [ask(1, "Leda", "Ship it?", 3)] } };

/** On a phone: no key to name. */
export const NoShortcut: Story = { args: { shortcut: false } };

/** Each asking session named with the task it runs, as the Tasks table names tasks, never sessions. */
export const WithTasks: Story = {
  args: {
    taskOf: (session) =>
      session === "GrumpyCarson" ? "Fix the flaky end-to-end login test" : null,
  },
};
