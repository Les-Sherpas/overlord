import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, waitFor } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { FileBody } from "./FileBody";

const CODE = `export function clamp(value: number, low: number, high: number): number {
  return Math.min(Math.max(value, low), high);
}
`;

const MARKDOWN =
  "# Merge graph\n\nThe queue merges **#741**, then rebases `#742` and `#745` on it.\n\n- one\n- two\n";

function file(kind: "markdown" | "code" | "text" | "json" | "binary", text: string | null) {
  return {
    blob: null,
    downloadable: true,
    kind,
    mtime: Date.UTC(2026, 10, 27, 10, 50),
    size: text?.length ?? 4096,
    text,
    truncated: false,
  };
}

const meta = {
  args: { file: file("code", CODE), line: null, path: "/w/overlord/web/src/lib/clamp.ts" },
  component: FileBody,
  decorators: [
    (Story) => (
      <div className="w-96 p-3">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Files/FileBody",
} satisfies Meta<typeof FileBody>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Code, its lines numbered. */
export const Code: Story = {};

/** A line asked for: it is marked and scrolled to. */
export const LineMarked: Story = { args: { line: 2 } };

const firstText = "Original line\n".repeat(80);
const updatedText = "Replaced line\n".repeat(80);
const original = file("text", firstText);
const replacement = file("text", updatedText);

function ReplacedPreview() {
  const [updated, setUpdated] = useState(false);
  const [path, setPath] = useState("/tmp/first.txt");
  return (
    <>
      <Button onClick={() => setUpdated(true)}>Replace content</Button>
      <Button onClick={() => setPath("/tmp/second.txt")}>Open second file</Button>
      <section
        aria-label="File preview"
        className="h-48 overflow-auto"
        // biome-ignore lint/a11y/noNoninteractiveTabindex: the preview must be scrollable by keyboard.
        tabIndex={0}
      >
        <FileBody file={updated ? replacement : original} line={60} path={path} />
      </section>
    </>
  );
}

/** Return to the requested line after a same-size edit or a different file with identical content. */
export const ReplacedAtSameLine: Story = {
  render: () => <ReplacedPreview />,
  play: async ({ canvas, userEvent }) => {
    const preview = canvas.getByRole("region", { name: "File preview" });
    const line = preview.querySelector('[data-line="60"]');
    const expectLineInView = () =>
      waitFor(async () => {
        const row = preview.querySelector('[data-line="60"]')?.getBoundingClientRect();
        const viewport = preview.getBoundingClientRect();
        await expect(row?.top).toBeGreaterThanOrEqual(viewport.top);
        await expect(row?.bottom).toBeLessThanOrEqual(viewport.bottom);
      });

    await expect(line).toHaveTextContent("Original line");
    await expectLineInView();
    preview.scrollTop = 0;
    await userEvent.click(canvas.getByRole("button", { name: "Replace content" }));
    await expect(preview.querySelector('[data-line="60"]')).toHaveTextContent("Replaced line");
    await expectLineInView();
    preview.scrollTop = 0;
    await userEvent.click(canvas.getByRole("button", { name: "Open second file" }));
    await expectLineInView();
  },
};

/** Markdown, drawn. */
export const Markdown: Story = {
  args: { file: file("markdown", MARKDOWN), path: "/w/notes/merge-graph.md" },
};

/** A binary file: no text to show, a download instead. */
export const Binary: Story = {
  args: { file: file("binary", null), path: "/w/build/overlord.tar.zst" },
};

/** The dark theme. */
export const CodeDark: Story = { globals: { theme: "dark" } };
