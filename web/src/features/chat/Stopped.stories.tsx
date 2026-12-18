import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPage } from "../../../.storybook/app";
import { Stopped } from "./Stopped";

const PANEL = snapshotOf(fixture);

const meta = {
  args: { panel: PANEL, project: "/test/workspace", session: "Ann" },
  component: Stopped,
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
  title: "Organisms/Chat/Stopped",
} satisfies Meta<typeof Stopped>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A worker's process is gone: why, and asking the main session to restart it. */
export const Worker: Story = {};

/** The main session itself: its remedy is the Terminal's `overlord restart`. */
export const MainSession: Story = { args: { session: "Lead" } };

/** The snapshot not read yet: the reason is the process's alone. */
export const NoSnapshot: Story = { args: { panel: undefined } };

/** The dark theme. */
export const WorkerDark: Story = { globals: { theme: "dark" } };
