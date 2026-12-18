import type { Meta, StoryObj } from "@storybook/react-vite";
import { withReading } from "../../../.storybook/frame";
import { ChipText } from "./Chip";

const meta = {
  args: {
    text: "Run /skill:answer-minecraft on @docs/mods.md and @src/app/ for [task H · fix-login · Fix the login redirect loop], then /compact",
  },
  component: ChipText,
  decorators: [withReading("wide", "text-(length:--chat-text) leading-(--chat-leading)")],
  title: "Molecules/Chat/Chip",
} satisfies Meta<typeof ChipText>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A sent message's words with its chips: a skill, a file, a folder, a task (its link) and a command. */
export const SentWords: Story = {};

/** With the session's commands read: a skill it does not have is a warning. */
export const MissingSkill: Story = {
  args: { session: "Ann", text: "Use /skill:nope here" },
  parameters: {
    api: {
      "GET /api/sessions/Ann/commands": {
        commands: [{ description: "Ship a feature", name: "skill:feature", source: "skill" }],
      },
    },
  },
};

/** A message a `/skill:<name>` invoked: the skill leads the words typed after it. */
export const LedBySkill: Story = {
  args: { session: "Ann", skill: "feature", text: "the login redirect" },
  parameters: {
    api: {
      "GET /api/sessions/Ann/commands": {
        commands: [{ description: "Ship a feature", name: "skill:feature", source: "skill" }],
      },
    },
    route: "/?project=/test/workspace",
  },
};

/** The dark theme. */
export const SentWordsDark: Story = { globals: { theme: "dark" } };
