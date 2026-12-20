import { formatCited } from "@overlord/core/chat/cite";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor, within } from "storybook/test";
import { NOW } from "../../../.storybook/app";
import { withReading } from "../../../.storybook/frame";
import { Message } from "./Message";

const SESSION = "SquishyLeavitt";
/** A 1×1 PNG, as a pasted picture arrives. */
const PIXEL =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

const meta = {
  args: {
    session: SESSION,
    entry: {
      at: NOW,
      id: "e1",
      key: `assistant:${NOW}`,
      role: "assistant",
      text: "Merged **#588** at `b62e750`. The queue picks up the next row in a minute.",
      ts: null,
    },
  },
  component: Message,
  decorators: [withReading("wide", "flex flex-col")],
  title: "Organisms/Chat/Message",
} satisfies Meta<typeof Message>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The session's words: unboxed markdown inside its turn. */
export const Assistant: Story = {};

export const AssistantWithList: Story = {
  args: {
    entry: {
      at: NOW,
      id: "e2",
      key: `assistant:${NOW + 1}`,
      role: "assistant",
      text: "Three things landed:\n\n- the footer's status line\n- the usage bar\n- `$` task references\n\n> Nothing is deployed yet.",
      ts: null,
    },
  },
};

/** What the user sent: a bubble on the right, its time shown on hover or focus within only. */
export const User: Story = {
  args: {
    entry: { at: NOW, id: "u1", key: `user:${NOW}`, role: "user", text: "Ship it.", ts: null },
  },
  play: async ({ canvasElement, userEvent }) => {
    const time = canvasElement.querySelector("time");
    await expect(time).not.toBeVisible();
    // A synthetic hover sets no `:hover`; a keyboard reaching into the message shows it the same way.
    await userEvent.tab();
    await waitFor(() => expect(time).toBeVisible());
  },
};

/** A reply that opens its turn: its time, the turn's start, shows on hover or focus within, and always on touch. */
export const AssistantOpeningTurn: Story = {
  args: { opens: true },
  play: async ({ canvasElement, userEvent }) => {
    const time = canvasElement.querySelector("time");
    await expect(time).not.toBeVisible();
    await userEvent.tab();
    await waitFor(() => expect(time).toBeVisible());
  },
};

/** A message citing two excerpts: each its own quote, linked to where it was said, then the words. */
export const UserCitingTwo: Story = {
  args: {
    entry: {
      at: NOW,
      id: "u2",
      key: `user:${NOW + 2}`,
      role: "user",
      text: formatCited(
        [
          {
            excerpt: "Approve as is?",
            source: { at: NOW - 60_000, author: SESSION, key: `assistant:${NOW - 60_000}` },
          },
          {
            excerpt: "Ship it tonight?",
            source: { at: NOW - 30_000, author: SESSION, key: `assistant:${NOW - 30_000}` },
          },
        ],
        "Yes to both",
      ),
      ts: null,
    },
  },
};

export const UserWithImage: Story = {
  args: {
    entry: {
      at: NOW,
      id: "u3",
      images: [{ data: PIXEL, mimeType: "image/png" }],
      key: `user:${NOW + 3}`,
      role: "user",
      text: "See this",
      ts: null,
    },
  },
};

/** The session's commands, as `GET /api/sessions/{id}/commands` lists them: what chips look skills and commands up in. */
const COMMANDS = {
  commands: [
    {
      description: "Minecraft or Create mod questions",
      name: "skill:answer-minecraft",
      source: "skill",
    },
    { description: "Ship a feature end to end", name: "skill:feature", source: "skill" },
  ],
};
const PROJECT_ROUTE = "/?project=%2Fp";

/** A skill invoked mid-sentence with `/skill:<name>`: its chip stays where it was typed, never the skill's text. */
export const UserInvokedSkill: Story = {
  args: {
    entry: {
      at: NOW,
      id: "u4",
      key: `user:${NOW + 4}`,
      role: "user",
      skill: "feature",
      text: "Ship the composer chips with /skill:feature tonight, then tell me what broke.",
      ts: null,
    },
  },
  parameters: {
    api: { [`GET /api/sessions/${SESSION}/commands`]: COMMANDS },
    route: PROJECT_ROUTE,
  },
  play: async ({ canvas }) => {
    await expect(await canvas.findByRole("button", { name: "skill feature" })).toBeVisible();
    // The chip stands in the middle of the sentence, between the words around it.
    await expect(canvas.getByText(/Ship the composer chips with/u).textContent).toMatch(
      /^Ship the composer chips with\s*feature\s*tonight, then tell me what broke\.$/u,
    );
  },
};

/** Every kind of chip in one message: a skill, one the session does not have, a ticket, a file. */
export const UserWithChips: Story = {
  args: {
    entry: {
      at: NOW,
      id: "u5",
      key: `user:${NOW + 5}`,
      role: "user",
      text: "Test /skill:answer-minecraft babiou, not /skill:nope for [task C · docs-sweep · Sweep the README] in @web/src/features/chat/Composer.tsx",
      ts: null,
    },
  },
  parameters: {
    api: { [`GET /api/sessions/${SESSION}/commands`]: COMMANDS },
    route: PROJECT_ROUTE,
  },
  play: async ({ canvas, userEvent }) => {
    const skill = await canvas.findByRole("button", { name: "skill answer-minecraft" });
    await expect(await canvas.findByRole("button", { name: "no such skill nope" })).toBeVisible();
    await expect(
      canvas.getByRole("button", { name: "file web/src/features/chat/Composer.tsx" }),
    ).toBeVisible();
    await expect(canvas.getByRole("link", { name: /Sweep the README/u })).toBeVisible();
    // The skill's description on keyboard focus.
    await userEvent.tab();
    await waitFor(() => expect(skill).toHaveFocus());
    const about = await within(document.body).findByText("Minecraft or Create mod questions");
    await waitFor(() => expect(about).toBeVisible());
  },
};

/** A turn that stopped early: one muted line. */
export const Notice: Story = {
  args: {
    entry: { at: NOW, id: "n1", key: null, role: "notice", text: "Interrupted by user", ts: null },
  },
};

/** A message another agent sent the session over IRC: overlordd's notice, drawn as from overlord, never as the user's. */
export const FromOverlord: Story = {
  args: {
    entry: {
      at: NOW,
      from: "overlord",
      id: "i1",
      key: "custom:1",
      role: "irc",
      text: "[merge] o/r#12 merged\nfrom overlord\n\nNext: none.",
      ts: null,
    },
  },
  play: async ({ canvas }) => {
    const line = canvas.getByRole("button", { name: /^Message from overlord to me: /u });
    await expect(line).toHaveAttribute("aria-expanded", "false");
    await expect(line).toBeVisible();
  },
};

/** A long message from another session: one line with an excerpt, the whole of it once opened. */
export const FromSessionOpened: Story = {
  args: {
    entry: {
      at: NOW,
      from: "BumpyHawking",
      id: "i2",
      key: "custom:2",
      role: "irc",
      text: "QUESTION: which of the two queues should the retry go through?\n\n- the shared one, which keeps the order\n- its own, which never blocks\n\nI recommend its own.",
      ts: null,
    },
  },
  play: async ({ canvas, userEvent }) => {
    const line = canvas.getByRole("button", { name: /^Message from BumpyHawking to me: /u });
    await userEvent.click(line);
    await expect(line).toHaveAttribute("aria-expanded", "true");
    await waitFor(() =>
      expect(canvas.getByText(/I recommend its own\./u, { selector: "p" })).toBeVisible(),
    );
  },
};
