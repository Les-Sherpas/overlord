import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { Button } from "@/components/atoms/Button";
import { postNotice } from "@/lib/notify";
import { withReading } from "../../../.storybook/frame";
import { withNotices } from "../../../.storybook/notify";
import { FloatingWork, WorkSlot } from "./WorkSlot";

const meta = {
  component: WorkSlot,
  decorators: [withNotices, withReading("wide")],
  parameters: {
    notices: () => {
      postNotice({
        area: "Todos",
        body: "Ask Clément whether the insurance claim went through",
        kind: "success",
        title: "Marked done",
        undo: { ms: 60_000, run: () => undefined },
      });
      postNotice({
        area: "Settings",
        body: "8.2 MB of 24 MB",
        kind: "loading",
        title: "Uploading demo.mov",
      });
    },
  },
  title: "Organisms/Notify/WorkSlot",
} satisfies Meta<typeof WorkSlot>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The work lines over the composer: an Undo bar and a line of work in flight. */
export const OverTheComposer: Story = {};

/** A receipt: a success the owner caused, for a moment. */
export const Receipt: Story = {
  parameters: {
    notices: () => void postNotice({ area: "Files", kind: "success", title: "Path copied" }),
  },
};

/** Nothing in flight: nothing drawn. */
export const Empty: Story = { parameters: { notices: () => undefined } };

function MovingWork() {
  const [composer, setComposer] = useState(false);
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap gap-2">
        <Button
          onClick={() =>
            postNotice({
              area: "Todos",
              kind: "success",
              title: "Marked done",
              undo: { ms: 8_000, run: () => undefined },
            })
          }
          size="dense"
        >
          Show Undo
        </Button>
        <Button onClick={() => setComposer(!composer)} size="dense" variant="outline">
          {composer ? "Close composer" : "Open composer"}
        </Button>
      </div>
      {composer ? (
        <section aria-label="Composer">
          <WorkSlot />
        </section>
      ) : null}
      <FloatingWork />
    </div>
  );
}

/** Move a running countdown between the floating host and the composer. */
export const MovingCountdown: Story = {
  parameters: { notices: () => undefined },
  render: () => <MovingWork />,
};

/** The dark theme. */
export const OverTheComposerDark: Story = { globals: { theme: "dark" } };
