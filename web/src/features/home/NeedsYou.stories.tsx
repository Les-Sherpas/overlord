import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPage } from "../../../.storybook/app";
import { NeedsYou } from "./NeedsYou";

/** The fixture with Bob's session ended and Cy's ticket stalled. */
const BUSY = {
  ...fixture,
  status: {
    ...fixture.status,
    sessions: fixture.status.sessions.map((a) =>
      a.name === "Bob" ? { ...a, pane_gone: true } : a,
    ),
  },
  table: {
    ...fixture.table,
    subjects: fixture.table.subjects.map((s) =>
      s.id === "D"
        ? {
            ...s,
            alerts: [{ detail: "the wait has been open since 07:40", kind: "stall", since: null }],
          }
        : s,
    ),
  },
};

const meta = {
  args: { project: "/test/workspace" },
  component: NeedsYou,
  decorators: [withPage],
  parameters: { api: { "GET /api/snapshot": BUSY }, layout: "fullscreen" },
  title: "Pages/Home/NeedsYou",
} satisfies Meta<typeof NeedsYou>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The home of a workspace with no main session: what waits on the owner, the asks, a stopped and a stalled session. */
export const Waiting: Story = {};

/** Nothing waits: nothing drawn. */
export const NothingWaits: Story = {
  parameters: { api: { "GET /api/snapshot": { ...fixture, asks: [] } } },
};

/** The dark theme. */
export const WaitingDark: Story = { globals: { theme: "dark" } };
