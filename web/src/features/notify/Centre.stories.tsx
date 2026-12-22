import type { Meta, StoryObj } from "@storybook/react-vite";
import { postFailure, postNotice } from "@/lib/notify";
import { DOCK_API, STORY_PROJECT, withDock, withDockTab } from "../../../.storybook/dock";
import { withNotices } from "../../../.storybook/notify";
import { Centre } from "./Centre";

/** What a busy hour leaves in the centre: failures, an update, a kept receipt. */
function busyHour() {
  postFailure(
    "Couldn't revoke the merge call",
    "overlordd refused the request: 409 Conflict\n  slot #452 is called (expires 14:32:10Z)",
    { area: "Merge" },
  );
  postFailure("Couldn't send", "The network dropped the request.", { area: "Chat" });
  postNotice({ area: "App", cause: "system", kind: "info", title: "Update available" });
  postNotice({
    area: "Processes",
    body: "cargo test -p overlord-db",
    details: "cargo test -p overlord-db --test schema",
    kind: "success",
    mono: true,
    title: "Running",
  });
}

const meta = {
  args: { project: STORY_PROJECT },
  component: Centre,
  decorators: [withDockTab, withNotices, withDock],
  parameters: { api: DOCK_API, notices: busyHour },
  title: "Organisms/Notify/Centre",
} satisfies Meta<typeof Centre>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The centre after a busy hour: what needs the owner first, then the rest by day. */
export const BusyHour: Story = {};

/** An unread failure with controls that remain usable after the row is read. */
export const Actionable: Story = {
  parameters: {
    notices: () =>
      postNotice({
        action: {
          label: "Retry upload",
          run: () => {
            postNotice({
              area: "Files",
              cause: "system",
              kind: "info",
              title: "Retry requested",
            });
          },
        },
        area: "Files",
        cause: "system",
        details: "Synthetic attachment rejected",
        kind: "error",
        title: "Couldn't upload the attachment",
      }),
  },
};

/** Nothing kept: the empty state. */
export const Empty: Story = { parameters: { notices: () => undefined } };

/** The dark theme. */
export const BusyHourDark: Story = { globals: { theme: "dark" } };
