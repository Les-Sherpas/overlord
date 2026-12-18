import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ReactNode, useEffect } from "react";
import { expect, within } from "storybook/test";
import { notifications, postFailure, postNotice } from "@/lib/notify";
import { NotifyLayer } from "./NotifyLayer";

const LONG_COMMAND =
  "sh -c 'cargo test -p overlord-db --test schema 2>&1 | grep \"test result\"; cargo test -p overlord --test config_settings the_dropped_rows 2>&1 | tail -30'";
const LONG_REASON =
  "overlordd refused the request: 409 Conflict\n  slot #452 is called (expires 14:32:10Z)\n  revoke the call first with:\n  overlord merge revoke 452 --repo Les-Sherpas/overlord";

/** The store outlives a story in the same iframe: each one starts empty, then says what happened. */
function Scenario({ run, children }: { readonly run: () => void; readonly children?: ReactNode }) {
  useEffect(() => {
    notifications.clear();
    run();
    return () => notifications.clear();
  }, [run]);
  return (
    <>
      <p className="p-4 text-sm text-muted-foreground">The page the notification lands on.</p>
      {children}
      <NotifyLayer />
    </>
  );
}

const meta = {
  component: NotifyLayer,
  parameters: { layout: "fullscreen" },
  title: "Organisms/Notify/NotifyLayer",
} satisfies Meta<typeof NotifyLayer>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A failure the owner caused pops up top centre as an alert and stays until dismissed. */
export const Failure: Story = {
  play: async ({ canvasElement }) => {
    const alert = await within(canvasElement.ownerDocument.body).findByRole("alert");
    await expect(alert).toHaveTextContent("Couldn't sign out");
    await expect(alert).toHaveTextContent("Failed · Account");
  },
  render: () => (
    <Scenario
      run={() =>
        void postFailure(
          "Couldn't sign out",
          "The network dropped the request. You're still signed in.",
          {
            action: { label: "Try again", run: () => undefined },
            area: "Account",
          },
        )
      }
    />
  ),
};

/** A raw reason is never the body: it is behind Details, monospace and scrolling. */
export const LongFailure: Story = {
  play: async ({ canvasElement }) => {
    const alert = await within(canvasElement.ownerDocument.body).findByRole("alert");
    await expect(within(alert).getByText("Details")).toBeVisible();
  },
  render: () => (
    <Scenario
      run={() => void postFailure("Couldn't pause merge-guard", LONG_REASON, { area: "Settings" })}
    />
  ),
};

/** A question from a session that waits for the owner: an alertdialog that does not take the focus. */
export const NeedsYou: Story = {
  play: async ({ canvasElement }) => {
    const dialog = await within(canvasElement.ownerDocument.body).findByRole("alertdialog");
    await expect(dialog).toHaveTextContent("Needs you · PuzzledCarson");
  },
  render: () => (
    <Scenario
      run={() =>
        void postNotice({
          action: { label: "Delete", run: () => undefined },
          area: "Ask",
          body: "They're merged and untouched for 9 days. Frees 3.1 GB.",
          cause: "agent",
          kind: "decision",
          secondary: { label: "Keep", run: () => undefined },
          session: "PuzzledCarson",
          title: "Delete 14 stale worktrees?",
        })
      }
    />
  ),
};

/** Five at once: one pop-up (the failure), the rest counted in the centre. */
export const Burst: Story = {
  play: async ({ canvasElement }) => {
    const body = within(canvasElement.ownerDocument.body);
    await expect(await body.findAllByRole("alert")).toHaveLength(1);
    await expect(body.getByText("Couldn't sign out")).toBeVisible();
  },
  render: () => (
    <Scenario
      run={() => {
        postNotice({ area: "Files", kind: "success", title: "Summarised" });
        postNotice({
          area: "PRs",
          cause: "agent",
          kind: "info",
          title: "FlimsyFranklin opened PR #1204",
        });
        postNotice({ area: "Chat", kind: "warning", title: "Answer copied, not sent" });
        postNotice({ area: "App", cause: "system", kind: "info", title: "Update available" });
        postFailure("Couldn't sign out", "", { area: "Account" });
      }}
    />
  ),
};

/** The same failure again is one pop-up with a count. */
export const Repeated: Story = {
  play: async ({ canvasElement }) => {
    await expect(await within(canvasElement.ownerDocument.body).findByText("×3")).toBeVisible();
  },
  render: () => (
    <Scenario
      run={() => {
        for (let i = 0; i < 3; i++) {
          postFailure("Couldn't copy the path", "", { area: "Files" });
        }
      }}
    />
  ),
};

/** What the owner can take back: the Undo bar for its window, paused under the pointer. */
export const Undo: Story = {
  play: async ({ canvasElement }) => {
    await expect(
      await within(canvasElement.ownerDocument.body).findByRole("button", { name: "Undo" }),
    ).toBeVisible();
  },
  render: () => (
    <Scenario
      run={() =>
        void postNotice({
          area: "Todos",
          body: "Ask Clément whether the insurance claim went through",
          kind: "success",
          title: "Marked done",
          undo: { ms: 10_000, run: () => undefined },
        })
      }
    />
  ),
};

/** A success the owner caused: a small receipt for a moment, not kept. */
export const Receipt: Story = {
  play: async ({ canvasElement }) => {
    await expect(
      await within(canvasElement.ownerDocument.body).findByTestId("notify-receipt"),
    ).toBeVisible();
  },
  render: () => (
    <Scenario
      run={() =>
        void postNotice({
          area: "Processes",
          body: LONG_COMMAND,
          details: LONG_COMMAND,
          kind: "success",
          mono: true,
          title: "Running",
        })
      }
    />
  ),
};

/** Work in flight is a line where the work is, which the outcome replaces in place. */
export const Progress: Story = {
  play: async ({ canvasElement }) => {
    await expect(
      await within(canvasElement.ownerDocument.body).findByTestId("notify-progress"),
    ).toBeVisible();
  },
  render: () => (
    <Scenario
      run={() =>
        void postNotice({
          area: "Settings",
          body: "8.2 MB of 24 MB",
          kind: "loading",
          title: "Uploading demo.mov",
        })
      }
    />
  ),
};
