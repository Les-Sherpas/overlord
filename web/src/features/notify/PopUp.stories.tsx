import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, within } from "storybook/test";
import { postFailure, postNotice } from "@/lib/notify";
import { withNotices } from "../../../.storybook/notify";
import { PopUp } from "./PopUp";

const meta = {
  component: PopUp,
  decorators: [withNotices],
  parameters: {
    layout: "fullscreen",
    notices: () =>
      void postFailure(
        "Couldn't sign out",
        "The network dropped the request. You're still signed in.",
        {
          action: { label: "Try again", run: () => undefined },
          area: "Account",
        },
      ),
  },
  title: "Organisms/Notify/PopUp",
} satisfies Meta<typeof PopUp>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A failure the owner caused: an alert, top centre, until dismissed. */
export const Failure: Story = {
  play: async ({ canvasElement }) => {
    await expect(await within(canvasElement.ownerDocument.body).findByRole("alert")).toBeVisible();
  },
};

/** A session's decision: a dialog with its two answers. */
export const Decision: Story = {
  parameters: {
    notices: () =>
      void postNotice({
        action: { label: "Open", run: () => undefined },
        area: "Ask",
        body: "Ann asks whether to open the pull request now or wait for a second look.",
        cause: "agent",
        kind: "decision",
        secondary: { label: "Later", run: () => undefined },
        session: "Ann",
        title: "Open the PR now?",
      }),
  },
};

/** overlordd's raw reason behind Details. */
export const WithDetails: Story = {
  parameters: {
    notices: () =>
      void postFailure(
        "Couldn't revoke the merge call",
        "overlordd refused the request: 409 Conflict\n  slot #452 is called (expires 14:32:10Z)",
        { area: "Merge" },
      ),
  },
};

/** The dark theme. */
export const FailureDark: Story = { globals: { theme: "dark" } };
