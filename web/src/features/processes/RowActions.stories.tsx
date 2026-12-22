import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, screen, userEvent, within } from "storybook/test";
import { NOW } from "../../../.storybook/app";
import { entry } from "./fixtures";
import { RowActions } from "./RowActions";

const QUEUED = entry({ id: "a", position: 1, running: false, session: "Bob" });

const meta = {
  args: {
    actions: { cancel: fn(), force: fn(), removeQueued: fn(), untrack: fn() },
    chat: { follow: fn(), href: "/sessions/Bob" },
    entry: QUEUED,
    task: { follow: fn(), href: "/tasks?task=port-the-queue" },
  },
  component: RowActions,
  title: "Molecules/Processes/RowActions",
} satisfies Meta<typeof RowActions>;

export default meta;
type Story = StoryObj<typeof meta>;

async function openMenu(canvasElement: HTMLElement, entry: typeof QUEUED) {
  await userEvent.click(
    within(canvasElement).getByRole("button", { name: `Actions for ${entry.command}` }),
  );
  await expect(await screen.findByRole("menu")).toBeVisible();
}

/** A queued entry's `⋯`, closed. */
export const Closed: Story = {};

/** Open: its command and where it runs, Open chat and task, Force run, and Remove from queue. */
export const Queued: Story = {
  play: ({ args, canvasElement }) => openMenu(canvasElement, args.entry),
};

/** The same in the dark. */
export const QueuedDark: Story = { ...Queued, globals: { theme: "dark" } };

/** A running one: Free its slot instead of Run now. */
export const Running: Story = { ...Queued, args: { entry: entry({ id: "r", running: true }) } };

/** The asking session on the provider fallback: the menu says which model and why. */
export const OnFallback: Story = {
  ...Queued,
  args: {
    fallback: {
      back: "anthropic/claude-opus-5-5",
      configured: "anthropic/claude-opus-5-5",
      model: "openai/gpt-6",
      reason: "Anthropic answered 529 overloaded",
      session: "Bob",
      since: new Date(NOW - 600_000).toISOString(),
      slug: "port-the-queue",
    },
  },
};

/** Removing a queued process asks first. */
export const RemoveQueuedAsks: Story = {
  play: async ({ args, canvasElement }) => {
    await openMenu(canvasElement, args.entry);
    await userEvent.click(await screen.findByRole("menuitem", { name: "Remove from queue" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Take it out of the queue?" });
    await expect(dialog).toBeVisible();
    await expect(within(dialog).getByRole("button", { name: "Remove from queue" })).toBeVisible();
  },
};
