import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { Markdown, type MarkdownImage } from "./Markdown";

const Thumb: MarkdownImage = ({ name, src }) => <img alt={name} src={src} />;

const meta = {
  args: {
    image: Thumb,
    text: [
      "## Merge queue",
      "",
      "Rebased on `main`, the gate is **green**: `bun run check` and `bun test ./test`.",
      "",
      "- #588 inline-ask: merging",
      "- #590 usage-footer: CI",
      "  - waiting on its self-review",
      "",
      "1. Rebase",
      "2. Gate",
      "3. Enqueue",
      "",
      "| PR | Phase | Self-review |",
      "| --- | --- | --- |",
      "| #588 | merging | clean |",
      "| #591 | rebasing | — |",
      "",
      "> The queue merges only once the row's holder has self-reviewed that exact head.",
      "",
      "```ts",
      'export const NOW = Date.parse("2026-11-27T09:00:00Z");',
      "```",
      "",
      "See [the pull request](https://github.com/Les-Sherpas/overlord/pull/588).",
    ].join("\n"),
  },
  component: Markdown,
  title: "Features/Common/Markdown",
} satisfies Meta<typeof Markdown>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Everything a session's reply uses: headings, lists, a table, a quote, code, a link. */
export const Reply: Story = {};

/** An outside image is never fetched: it is a link to it. */
export const OutsideImage: Story = { args: { text: "![a chart](https://example.com/chart.png)" } };

/**
 * A reply in the chat's reading column: prose and the code block at the measure, the code's long line scrolling inside
 * it; the wide table growing right of it to the room the pane has, scrolling inside itself past that.
 */
export const InTheChat: Story = {
  args: {
    text: [
      "## Findings",
      "",
      "The column holds about 66 characters a line, whatever the pane's width, so a long reply reads at the same pace on a 1280 laptop and on a 1920 screen; a link like [the report](https://example.com/report) keeps its underline.",
      "",
      "| # | File | Line | Severity | Finding | Fix |",
      "| --- | --- | --- | --- | --- | --- |",
      "| 1 | web/src/features/chat/Transcript.tsx | 139 | high | the log has no maximum width | cap it at the measure |",
      "| 2 | web/src/components/Markdown.tsx | 101 | medium | paragraphs sit 8 px apart | 1 em |",
      "",
      "```ts",
      'const measure = "calc(var(--chat-text) * var(--measure-em))"; // the reading column, in characters of the chat size',
      "```",
    ].join("\n"),
  },
  decorators: [
    (Story) => (
      <div className="reading @container w-[min(72rem,95vw)]">
        <div className="chat-face mx-auto w-full max-w-(--measure) text-(length:--chat-text) leading-(--chat-leading)">
          <Story />
        </div>
      </div>
    ),
  ],
  play: async ({ canvasElement }) => {
    const prose = canvasElement.querySelector("p");
    const pre = canvasElement.querySelector("pre");
    if (prose === null || pre === null) {
      throw new Error("no paragraph or code block");
    }
    // The block's right edge stays at the prose's (the measure); its long line scrolls inside it.
    await expect(pre.getBoundingClientRect().right).toBeLessThanOrEqual(
      prose.getBoundingClientRect().right + 0.5,
    );
    await expect(pre.scrollWidth).toBeGreaterThan(pre.clientWidth);
  },
};
