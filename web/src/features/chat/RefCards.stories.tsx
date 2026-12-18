import { type Chip, chipLabel, type RefRange } from "@overlord/core/chat/chips";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { createRef } from "react";
import { withReading } from "../../../.storybook/frame";
import { RefCards } from "./RefCards";
import { COMPOSER_TEXT } from "./text";

/** `parts` as the composer's text, each chip a label, with the ranges its marks cover. */
function labelled(...parts: readonly (string | Chip)[]): { text: string; refs: RefRange[] } {
  let text = "";
  const refs: RefRange[] = [];
  for (const part of parts) {
    if (typeof part === "string") {
      text += part;
    } else {
      const label = chipLabel(part);
      refs.push({ chip: part, end: text.length + label.length, start: text.length });
      text += label;
    }
  }
  return { refs, text };
}

const ALL = labelled(
  "Not ",
  { command: "skill:nope", kind: "skill", name: "nope" },
  " but ",
  { command: "skill:feature", kind: "skill", name: "feature" },
  " on ",
  { kind: "file", path: "src/auth/guard.ts" },
  " in ",
  { kind: "file", path: "src/auth/" },
  " for ",
  { kind: "task", task: { id: "H", slug: "fix-login", title: "Fix the login redirect loop" } },
);

const meta = {
  args: {
    catalog: {
      bare: new Set(),
      commands: new Map(),
      skills: new Map([["feature", "Ship a feature end to end"]]),
    },
    marks: { current: [] },
    mirror: createRef<HTMLDivElement>(),
    refs: ALL.refs,
    text: ALL.text,
  },
  component: RefCards,
  decorators: [
    withReading("wide"),
    (Story, { args }) => (
      <div className="relative rounded-lg border bg-card p-3">
        <div className={`relative whitespace-pre-wrap ${COMPOSER_TEXT}`}>
          <Story />
          <span className="relative">{args.text}</span>
        </div>
      </div>
    ),
  ],
  title: "Molecules/Chat/RefCards",
} satisfies Meta<typeof RefCards>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The marks under the box's text: a skill, a file, a folder, a task, and a skill the session does not have (warn). */
export const EveryKind: Story = {};

/** The dark theme. */
export const EveryKindDark: Story = { globals: { theme: "dark" } };
