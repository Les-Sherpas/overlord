import mono from "@fontsource-variable/jetbrains-mono/files/jetbrains-mono-latin-wght-normal.woff2?url";
import type { Citation } from "@overlord/core/chat/cite";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, fn } from "storybook/test";
import { Cited } from "./Cited";

const AT = Date.parse("2026-11-27T06:12:00.000Z");
const plan: Citation = {
  excerpt:
    "I'd ship the registry install now and leave the vendored tarball as a fallback if the cache sweep bites.",
  source: { at: AT, author: "Lead", key: "assistant:1" },
};

const meta = {
  title: "Organisms/Chat/Cited",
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
    await userEvent.click(await canvas.findByRole("button", { name: "More" }));
    await expect(canvas.getByRole("button", { name: "Less" })).toBeTruthy();
  },
};

/** Even a short excerpt can overflow its preview when it has line breaks. */
export const ShortMultiline: Story = {
  args: {
    citation: { ...plan, excerpt: "First line\nSecond line\nThird line\nFourth line" },
  },
  play: async ({ canvas, userEvent }) => {
    const quote = canvas.getByText(/Fourth line/u);
    const more = await canvas.findByRole("button", { name: "More" });
    await expect(quote.clientHeight).toBeLessThan(quote.scrollHeight);
    await userEvent.click(more);
    await expect(canvas.getByRole("button", { name: "Less" })).toHaveAttribute(
      "aria-expanded",
      "true",
    );
    await expect(quote.clientHeight).toBe(quote.scrollHeight);
    await userEvent.click(canvas.getByRole("button", { name: "Less" }));
    await expect(quote.clientHeight).toBeLessThan(quote.scrollHeight);
  },
};

/** An overflowing note also needs a disclosure, independently of the excerpt. */
export const ShortMultilineNote: Story = {
  args: {
    citation: { ...plan, excerpt: "For review", comment: "Good start\nPlease clarify\nThen ship" },
  },
  play: async ({ canvas, userEvent }) => {
    const note = canvas.getByText(/Then ship/u);
    const more = await canvas.findByRole("button", { name: "More" });
    await expect(note.clientHeight).toBeLessThan(note.scrollHeight);
    await userEvent.click(more);
    await expect(note.clientHeight).toBe(note.scrollHeight);
  },
};

const delayedFace = "Citation font swap";

/** The third line fits in the fallback, but wraps once the wide face arrives. The clamp itself does not resize. */
export const LateFont: Story = {
  args: {
    citation: { ...plan, excerpt: `First line\nSecond line\n${"i".repeat(72)}` },
  },
  render: (args) => (
    <div style={{ fontFamily: `"${delayedFace}", "Geist Variable", sans-serif` }}>
      <Cited {...args} />
    </div>
  ),
  play: async ({ canvas, userEvent }) => {
    const quote = await canvas.findByText(/Second line/u);
    await document.fonts.ready;
    const { clientHeight, clientWidth } = quote;
    await expect(quote.scrollHeight).toBe(clientHeight);
    await expect(canvas.queryByRole("button", { name: "More" })).not.toBeInTheDocument();

    const face = new FontFace(delayedFace, `url("${mono}")`, { display: "swap" });
    document.fonts.add(face);
    try {
      // Reading the quote's layout starts the browser's own font load.
      await expect(quote.clientHeight).toBe(clientHeight);
      await face.loaded;
      const more = await canvas.findByRole("button", { name: "More" });
      await expect(quote.clientHeight).toBe(clientHeight);
      await expect(quote.clientWidth).toBe(clientWidth);
      await expect(quote.scrollHeight).toBeGreaterThan(clientHeight);
      await userEvent.click(more);
      await expect(quote.clientHeight).toBe(quote.scrollHeight);
    } finally {
      document.fonts.delete(face);
    }
    await userEvent.click(canvas.getByRole("button", { name: "Less" }));
    await expect(canvas.queryByRole("button", { name: "More" })).not.toBeInTheDocument();
  },
};

/** In the composer, before sending: removable; the user's comment is typed in the composer's own box. */
export const InComposer: Story = {
  args: { citation: plan, remove: fn() },
  play: async ({ args, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: /^Remove the citation of Lead/u }));
    await expect(args.remove).toHaveBeenCalledOnce();
  },
};

/** Two citations stacked above the composer's box, each removable. */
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
              remove={() => setCited((now) => now.filter((_, i) => i !== index))}
            />
          </li>
        ))}
      </ul>
    );
  },
};
