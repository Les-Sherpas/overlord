import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { DockHost, withDock } from "../../../.storybook/dock";

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();

/** The fixture's tickets, spread over the week so This week has bars, and one stuck so Tasks names it. */
const SUBJECTS = fixture.table.subjects.map((s, i) => ({
  ...s,
  closed: i % 2 === 0 ? null : ago(60 * 24 * i + 30),
  created: ago(60 * 24 * (i + 1)),
}));

const SLOT = {
  ...(fixture.status.merge_slots[0] ?? {}),
};

const BUSY = {
  ...fixture,
  status: {
    ...fixture.status,
    merge_slots: fixture.status.merge_slots.length === 0 ? [] : [SLOT],
    review_waiting: 1,
  },
  table: { ...fixture.table, subjects: SUBJECTS },
};

const QUIET = {
  ...fixture,
  asks: [],
  status: { ...fixture.status, merge_slots: [], review_waiting: null },
  table: { ...fixture.table, subjects: [] },
};

/** The reference plugin's screen, opted in as a medium card. */
const WITH_CARD = {
  ...REFERENCE_VIEW,
  plugins: REFERENCE_VIEW.plugins.map((plugin) => ({
    ...plugin,
    screens: plugin.screens.map((screen) => ({ ...screen, card: { size: "m" } })),
  })),
};

const PLUGINS_OFF = { ...REFERENCE_VIEW, plugins: [] };

/** The Dashboard as the dock's resident tab, the dock a column on the right. */
const meta = {
  component: DockHost,
  decorators: [withDock],
  parameters: {
    api: { "GET /api/plugins": PLUGINS_OFF, "GET /api/snapshot": BUSY },
    layout: "fullscreen",
  },
  title: "Features/Dashboard/Dashboard",
} satisfies Meta<typeof DockHost>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Tasks, the week and the merge queue, from the fixture workspace. */
export const Default: Story = {};

/** The same in the dark. */
export const DefaultDark: Story = { globals: { theme: "dark" } };

/** A plugin screen opted in as a card: the host draws its head, the plugin its frame (loading here). */
export const WithAPluginCard: Story = {
  parameters: {
    api: {
      "GET /api/plugins": WITH_CARD,
      "GET /api/snapshot": BUSY,
      "POST /api/plugins/reference/screens/main/frame": NEVER_ANSWERED,
    },
  },
};

/** Nothing to say yet: the invitation to have a card built. */
export const Empty: Story = {
  parameters: { api: { "GET /api/plugins": PLUGINS_OFF, "GET /api/snapshot": QUIET } },
};

/** Empty, in the dark. */
export const EmptyDark: Story = { ...Empty, globals: { theme: "dark" } };
