import type { NoticeEntry } from "@overlord/core/notify/notify";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { withReading } from "../../../.storybook/frame";
import { ProgressLine, Receipt, UndoBar } from "./WorkLines";

/** A live entry as the store holds it. */
function entry(
  over: Partial<NoticeEntry["notice"]> & Pick<NoticeEntry["notice"], "kind" | "title">,
): NoticeEntry {
  const at = Date.now();
  return {
    again: 0,
    at,
    count: 1,
    id: 1,
    last: at,
    live: true,
    notice: { area: "Todos", cause: "you", ...over },
    placement: "undo",
    read: false,
  };
}

const meta = {
  args: {
    entry: entry({
      body: "Ask Clément whether the insurance claim went through",
      kind: "success",
      title: "Marked done",
      undo: { ms: 60_000, run: () => undefined },
    }),
  },
  component: UndoBar,
  decorators: [withReading("wide")],
  title: "Molecules/Notify/WorkLines",
} satisfies Meta<typeof UndoBar>;

export default meta;
type Story = StoryObj<typeof meta>;

/** What the owner can take back, for its window, paused under the pointer. */
export const Undo: Story = {};

/** A small receipt for a moment. */
export const ReceiptLine: Story = {
  render: () => <Receipt entry={entry({ kind: "success", title: "Path copied" })} ms={60_000} />,
};

/** Work in flight. */
export const Progress: Story = {
  render: () => (
    <ProgressLine
      entry={entry({ body: "8.2 MB of 24 MB", kind: "loading", title: "Uploading demo.mov" })}
    />
  ),
};

/** The dark theme. */
export const UndoDark: Story = { globals: { theme: "dark" } };
