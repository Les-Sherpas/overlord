import type { Meta, StoryObj } from "@storybook/react-vite";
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
