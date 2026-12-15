import type { Citation } from "@overlord/core/chat/cite";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, fn } from "storybook/test";
import { CommentField } from "@/components/cite/CommentField";
import { Cited } from "./Cited";

const AT = Date.parse("2026-11-27T06:12:00.000Z");
const plan: Citation = {
  excerpt:
    "I'd ship the registry install now and leave the vendored tarball as a fallback if the cache sweep bites.",
  source: { at: AT, author: "Lead", key: "assistant:1" },
};

const meta = {
  title: "Features/Chat/Cited",
  component: Cited,
  args: { citation: { ...plan, comment: "Agreed, but say what the user has to provide once." } },
  decorators: [
    (Story) => (
      <div className="w-96">
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof Cited>;

export default meta;
type Story = StoryObj<typeof meta>;

/** In a sent message: the excerpt, then the comment that answers it; the source line jumps to the cited message. */
export const Sent: Story = {
  args: { jump: true },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("button", { name: /^Lead/u })).toBeTruthy();
  },
};

/** In a sent message, cited bare: today's plain citation. */
export const SentBare: Story = { args: { citation: plan, jump: true } };

/** A long excerpt and comment, clamped: "More" opens both, "Less" folds them again. */
export const Long: Story = {
  args: {
    citation: {
      ...plan,
      comment: Array.from({ length: 4 }, () => "Say what the user provides once, and why.").join(
        " ",
      ),
      excerpt: Array.from({ length: 6 }, () => plan.excerpt).join(" "),
    },
  },
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "More" }));
    await expect(canvas.getByRole("button", { name: "Less" })).toBeTruthy();
  },
};

/** In the composer, before sending: removable, its comment editable in place. */
export const InComposer: Story = {
  args: { edit: fn(), remove: fn() },
  play: async ({ args, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: /^Agreed/u }));
    const field = canvas.getByRole("textbox", { name: /^Comment on the citation of Lead/u });
    await userEvent.clear(field);
    await userEvent.type(field, "Ship it.{Enter}");
    await expect(args.edit).toHaveBeenCalledWith("Ship it.");
  },
};

/** In the composer without a comment: "Add a comment" opens the field. */
export const InComposerBare: Story = { args: { citation: plan, edit: fn(), remove: fn() } };

/** Two commented citations stacked above the composer's box, each removable. */
export const Stacked: Story = {
  render: () => {
    const [cited, setCited] = useState<readonly Citation[]>([
      { ...plan, comment: "Agreed." },
      {
        comment: "Not yet: the review is pending.",
        excerpt: "Shall I enqueue #593?",
        source: { at: AT + 60_000, author: "Lead", key: "assistant:2" },
      },
    ]);
    return (
      <ul aria-label="Cited in the next message" className="flex flex-col gap-2">
        {cited.map((citation, index) => (
          <li key={citation.excerpt}>
            <Cited
              citation={citation}
              edit={(comment) =>
                setCited((now) => now.map((c, i) => (i === index ? { ...c, comment } : c)))
              }
              remove={() => setCited((now) => now.filter((_, i) => i !== index))}
            />
          </li>
        ))}
      </ul>
    );
  },
};

/** The field the selection's Cite opens: Enter saves, Esc cancels, an empty comment saves as none. */
export const Field: StoryObj<typeof CommentField> = {
  render: (args) => (
    <div className="w-80 rounded-lg bg-popover p-2 text-popover-foreground shadow-md ring-1 ring-foreground/10">
      <CommentField {...args} />
    </div>
  ),
  args: { label: "Comment on the cited excerpt", onCancel: fn(), onSave: fn() },
  play: async ({ args, canvas, userEvent }) => {
    await userEvent.type(canvas.getByRole("textbox"), "Why the fallback?{Enter}");
    await expect(args.onSave).toHaveBeenCalledWith("Why the fallback?");
    await userEvent.keyboard("{Escape}");
    await expect(args.onCancel).toHaveBeenCalledOnce();
  },
};
