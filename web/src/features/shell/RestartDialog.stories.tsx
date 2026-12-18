import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, screen } from "storybook/test";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { RestartDialog } from "./RestartDialog";

const RUN = 1_800_000_000;

const meta = {
  args: { onOpenChange: fn(), open: true },
  component: RestartDialog,
  parameters: {
    api: {
      "GET /api/restart": { refusal: null, started_ts: RUN },
      "POST /api/restart": NEVER_ANSWERED,
    },
  },
  title: "Organisms/Shell/RestartDialog",
} satisfies Meta<typeof RestartDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

/** What a restart does, Cancel focused first so Enter never restarts. */
export const Confirm: Story = {
  play: async () => {
    await expect(await screen.findByRole("button", { name: "Cancel" })).toHaveFocus();
  },
};

/** The same in the dark. */
export const ConfirmDark: Story = { globals: { theme: "dark" } };

/** overlordd refuses a restart now: the reason, and Restart disabled. */
export const Refused: Story = {
  parameters: {
    api: {
      "GET /api/restart": {
        refusal: "a merge is running on #742; restart once it lands",
        started_ts: RUN,
      },
    },
  },
  play: async () => {
    await expect(
      await screen.findByText("a merge is running on #742; restart once it lands"),
    ).toBeVisible();
    await expect(screen.getByRole("button", { name: "Restart overlord" })).toBeDisabled();
  },
};

/** Restart pressed: the dialog stays, says "Restarting…" and cannot be dismissed. */
export const Restarting: Story = {
  play: async ({ userEvent }) => {
    await userEvent.click(await screen.findByRole("button", { name: "Restart overlord" }));
    await expect(await screen.findByText("Restarting…")).toBeVisible();
  },
};
