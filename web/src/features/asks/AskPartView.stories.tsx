import type { FormControl } from "@overlord/core/asks/parseForm";
import { parseAsk } from "@overlord/core/asks/parseForm";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { fn } from "storybook/test";
import { DEPLOY, KEY } from "@/features/questions/fixtures";
import { withPanel } from "../../../.storybook/app";
import { AskPartView } from "./AskPartView";

const CHOICES =
  '<form><p>Which reviewers?</p><fieldset><legend>Reviewers</legend><label><input type="checkbox" name="r" value="ann" checked> Ann</label><label><input type="checkbox" name="r" value="bob"> Bob</label></fieldset><label>Why <textarea name="why" required></textarea></label><label>How many <input type="number" name="n" min="1" max="3"></label></form>';

/** Every part of `html` as the row draws it, each control's changes held in state. */
function Form({
  html,
  problem,
  disabled,
}: {
  readonly html: string;
  readonly problem: string | null;
  readonly disabled: boolean;
}) {
  const [parts, setParts] = useState(() => parseAsk(html, { other: true }));
  return (
    <div className="flex w-96 flex-col gap-3 text-sm">
      {parts.map((part, i) => (
        <AskPartView
          disabled={disabled}
          // biome-ignore lint/suspicious/noArrayIndexKey: a form's parts keep their order.
          key={i}
          lead={i === 0}
          onChange={(next: FormControl) =>
            setParts((all) => all.map((p, j) => (j === i ? next : p)))
          }
          part={part}
          problem={part.kind === "prose" ? null : problem}
          session="Lead"
        />
      ))}
    </div>
  );
}

const meta = {
  args: {
    disabled: false,
    onChange: fn(),
    part: { heading: false, kind: "prose", text: "" },
    problem: null,
    session: "Lead",
  },
  component: AskPartView,
  decorators: [withPanel],
  render: (args) => <Form disabled={args.disabled} html={DEPLOY} problem={args.problem} />,
  title: "Molecules/Asks/AskPartView",
} satisfies Meta<typeof AskPartView>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The lead's prose at full contrast, then a radio group with its Other. */
export const Radio: Story = {};

/** The same in the dark. */
export const RadioDark: Story = { globals: { theme: "dark" } };

/** A text field. */
export const Text: Story = {
  render: (args) => <Form disabled={args.disabled} html={KEY} problem={args.problem} />,
};

/** Checkboxes, a required text area and a bounded number. */
export const Mixed: Story = {
  render: (args) => <Form disabled={args.disabled} html={CHOICES} problem={args.problem} />,
};

/** Every control saying what is wrong with it. */
export const Problem: Story = { ...Mixed, args: { problem: "Answer this one before sending." } };

/** While the reply goes out: every control disabled. */
export const Disabled: Story = { ...Mixed, args: { disabled: true } };
