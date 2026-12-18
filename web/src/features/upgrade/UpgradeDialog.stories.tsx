import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { UpgradeDialog } from "./UpgradeDialog";

/** A check an hour before the story opens. */
const CHECKED = Math.floor(Date.now() / 1000) - 3600;

const CURRENT: UpgradeStatus = {
  check_error: null,
  checked_ts: CHECKED,
  host_says: "Upgrade now installs the release on this server at once, with apt.",
  installed: "0.4.0",
  installed_commit: "a".repeat(40),
  installed_why: null,
  installs_now: true,
  last_requested_ts: null,
  latest: "0.4.0",
  log_tail: null,
  notes_url: "https://github.com/Les-Sherpas/overlord/releases/tag/v0.4.0",
  outcome: null,
  requested_ts: null,
  state: "current",
  target: null,
  workspace: "/perso/workspace",
};

const meta = {
  title: "Organisms/Upgrade/UpgradeDialog",
  component: UpgradeDialog,
  args: { onOpenChange: fn(), open: true, status: CURRENT },
} satisfies Meta<typeof UpgradeDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Up to date: the installed release and when it was checked. */
export const Current: Story = {};

/** A release is out: its notes, and Upgrade. */
export const Available: Story = {
  args: {
    status: {
      ...CURRENT,
      latest: "0.5.0",
      notes_url: "https://github.com/Les-Sherpas/overlord/releases/tag/v0.5.0",
      state: "available",
      target: "0.5.0",
    },
  },
};

/** The check failed. */
export const CheckFailed: Story = {
  args: { status: { ...CURRENT, check_error: "GitHub answered 503" } },
};

/** The same in the dark. */
export const Dark: Story = { ...Available, globals: { theme: "dark" } };
