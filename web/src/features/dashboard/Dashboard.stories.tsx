import type { Lenses } from "@overlord/api/client/types.gen";
import { dashboardLayoutQuery } from "@overlord/api/dashboard/layout";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { useDock } from "@/features/dock/DockProvider";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { DockHost, withDock } from "../../../.storybook/dock";
import { Dashboard } from "./Dashboard";

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
/** `17/12` for the day `days` back, as the done file dates a step. */
const doneAgo = (days: number) => {
  const d = new Date(Date.now() - days * 86_400_000);
  return `${String(d.getDate()).padStart(2, "0")}/${String(d.getMonth() + 1).padStart(2, "0")}`;
};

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
  },
  table: { ...fixture.table, subjects: SUBJECTS },
};

const QUIET = {
  ...fixture,
  asks: [],
  status: { ...fixture.status, merge_slots: [] },
  table: { ...fixture.table, subjects: [] },
};

/** The reference plugin's screen, opted in as a card of `size`. */
const withCard = (size: "s" | "m" | "l") => ({
  ...REFERENCE_VIEW,
  plugins: REFERENCE_VIEW.plugins.map((plugin) => ({
    ...plugin,
    screens: plugin.screens.map((screen) => ({ ...screen, card: { size } })),
  })),
});

/** Two chantiers as `GET /api/chantiers` reads them from the owner's file: made-up steps, one in progress. */
const CHANTIERS = {
  chantiers: [
    {
      steps: [
        {
          line: "- [~] Rewrite the pricing page · 40%",
          percent: 40,
          position: 0,
          state: "doing",
          text: "Rewrite the pricing page",
        },
        {
          line: "- [ ] Check the redirects after the move [ticket:fix-redirects]",
          position: 1,
          state: "todo",
          text: "Check the redirects after the move [ticket:fix-redirects]",
          ticket: "fix-redirects",
        },
        {
          line: "- [ ] Fix the footer links on the help centre pages, then re-import the export and check that no page lost its table of contents",
          position: 2,
          state: "todo",
          text: "Fix the footer links on the help centre pages, then re-import the export and check that no page lost its table of contents",
        },
      ],
      title: "Website",
    },
    {
      steps: [
        {
          line: "- [ ] Publish the March issue",
          position: 0,
          state: "todo",
          text: "Publish the March issue",
        },
      ],
      title: "Newsletter",
    },
  ],
  configured: true,
  default_section: "To do",
  done: [
    {
      steps: [
        `Move the blog to the new domain [ticket:blog-move] · fait ${doneAgo(0)}`,
        `Pick the new hosting · fait ${doneAgo(30)}`,
        "Write the migration plan",
      ],
      title: "Website",
    },
    { steps: [`Send the February issue · fait ${doneAgo(1)}`], title: "Newsletter" },
  ],
  titles: ["Website", "Newsletter"],
  week_start: "wednesday",
};

const PLUGINS_OFF = { ...REFERENCE_VIEW, plugins: [] };

const NO_LAYOUT = { cards: [] };

/** The cards the user has rearranged: the week wide on top, tasks and the merge queue below it, side by side. */
const ARRANGED = {
  cards: [
    { col: 0, h: 2, ref: "week", row: 0, w: 2 },
    { col: 0, h: 3, ref: "tasks", row: 2, w: 1 },
    { col: 1, h: 2, ref: "merge", row: 2, w: 1 },
  ],
};

/** The Dashboard as the dock's resident tab, the dock a column on the right. */
const meta = {
  component: DockHost,
  decorators: [withDock],
  parameters: {
    api: {
      "GET /api/dashboard/layout": NO_LAYOUT,
      "GET /api/plugins": PLUGINS_OFF,
      "GET /api/snapshot": BUSY,
    },
    docs: { story: { inline: false } },
    layout: "fullscreen",
  },
  title: "Organisms/Dashboard/Dashboard",
} satisfies Meta<typeof DockHost>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Tasks, the week and the merge queue, from the fixture workspace. */
export const Default: Story = {};

/** The owner's chantiers (`chantiers.file` and `chantiers.done-file` set): a tick moves a step to the done file. */
export const WithChantiers: Story = {
  parameters: {
    api: {
      "GET /api/chantiers": CHANTIERS,
      "GET /api/plugins": PLUGINS_OFF,
      "GET /api/snapshot": BUSY,
    },
  },
};

/** The chantiers in the dark. */
export const WithChantiersDark: Story = { ...WithChantiers, globals: { theme: "dark" } };

/** The same in the dark. */
export const DefaultDark: Story = { globals: { theme: "dark" } };

/** A plugin screen opted in as a card: the host draws its head, the plugin its frame (loading here). */
export const WithAPluginCard: Story = {
  parameters: {
    api: {
      "GET /api/dashboard/layout": NO_LAYOUT,
      "GET /api/plugins": withCard("m"),
      "GET /api/snapshot": BUSY,
      "POST /api/plugins/reference/screens/main/frame": NEVER_ANSWERED,
    },
  },
};

/** A large card: three rows of the grid, for a list whose rows wrap. */
export const WithALargePluginCard: Story = {
  parameters: {
    api: {
      "GET /api/dashboard/layout": NO_LAYOUT,
      "GET /api/plugins": withCard("l"),
      "GET /api/snapshot": BUSY,
      "POST /api/plugins/reference/screens/main/frame": NEVER_ANSWERED,
    },
  },
};

/** Two lenses agents set with `lens_set`: a number with its label, and a small table kept fresh by a script. */
const LENSES = {
  lenses: [
    {
      actions: [],
      created_ts: 1_800_000_000,
      html: `<div style="display:flex;align-items:baseline;gap:.5rem"><span style="font-size:2rem;font-weight:600;color:var(--foreground)">14</span><span style="color:var(--muted-foreground)">deploys this week</span></div>`,
      id: "deploys",
      placement: "dashboard",
      question: null,
      script: null,
      session: null,
      set_by: "builder-2",
      set_ts: 1_800_000_000,
      template: null,
      title: "Deploys",
    },
    {
      actions: [],
      created_ts: 1_800_000_000,
      html: `<table style="width:100%;border-collapse:collapse;font-size:.85em"><thead><tr><th style="text-align:left">Service</th><th style="text-align:right">p95</th><th style="text-align:right">Errors</th></tr></thead><tbody><tr><td>api</td><td style="text-align:right">182 ms</td><td style="text-align:right">0.1%</td></tr><tr><td>front</td><td style="text-align:right">96 ms</td><td style="text-align:right">0%</td></tr><tr><td>worker</td><td style="text-align:right">1.4 s</td><td style="text-align:right">2.3%</td></tr></tbody></table>`,
      id: "latency",
      placement: "dashboard",
      question: null,
      script: {
        error: null,
        every_s: 300,
        reasons: null,
        refreshed_ts: 1_800_000_000,
        review: "pending",
      },
      session: null,
      set_by: "builder-2",
      set_ts: 1_800_000_000,
      template: null,
      title: "Latency by service",
    },
  ],
} satisfies Lenses;

/** Lenses agents set: their HTML in the sandboxed lens frame, one still waiting for its script's review. */
export const WithLens: Story = {
  parameters: {
    api: {
      "GET /api/lenses": LENSES,
      "GET /api/dashboard/layout": NO_LAYOUT,
      "GET /api/plugins": PLUGINS_OFF,
      "GET /api/snapshot": QUIET,
    },
  },
  play: async ({ canvas }) => {
    await Promise.all([
      canvas.findByRole("region", { name: "Deploys" }),
      canvas.findByRole("region", { name: "Latency by service" }),
    ]);
  },
};

/** The lenses in the dark. */
export const WithLensDark: Story = { ...WithLens, globals: { theme: "dark" } };

/** Nothing to say yet: the invitation to have a card built. */
export const Empty: Story = {
  parameters: {
    api: {
      "GET /api/dashboard/layout": NO_LAYOUT,
      "GET /api/plugins": PLUGINS_OFF,
      "GET /api/snapshot": QUIET,
    },
  },
};

/** Empty, in the dark. */
export const EmptyDark: Story = { ...Empty, globals: { theme: "dark" } };

/** The Dashboard in a dock `width` px wide: two columns at any width. */
const atWidth = (width: number): Story => ({
  parameters: {
    api: {
      "GET /api/dashboard/layout": ARRANGED,
      "GET /api/plugins": withCard("m"),
      "GET /api/snapshot": BUSY,
      "POST /api/plugins/reference/screens/main/frame": NEVER_ANSWERED,
      "PUT /api/dashboard/layout": ARRANGED,
    },
  },
  render: () => (
    <div className="flex h-[52rem] flex-col bg-card" style={{ width }}>
      <Dashboard />
    </div>
  ),
});

/** The dock's default width: two columns, the arranged layout, grips present. */
export const Width384 = atWidth(384);

/** A wide dock: two columns, the arranged layout. */
export const Width1440 = atWidth(1440);

/** Wide, in the dark. */
export const Width1440Dark: Story = { ...Width1440, globals: { theme: "dark" } };

function LayoutRefreshDashboard() {
  const { project } = useDock();
  const client = useQueryClient();
  const [refresh, setRefresh] = useState<"idle" | "armed" | "sent">("idle");
  useEffect(() => {
    if (refresh !== "armed") {
      return;
    }
    const timer = window.setTimeout(() => {
      setRefresh("sent");
      void client.invalidateQueries(dashboardLayoutQuery(project));
    }, 3_000);
    return () => window.clearTimeout(timer);
  }, [client, project, refresh]);
  return (
    <div className="flex h-[52rem] w-96 flex-col bg-card">
      <div className="flex items-center gap-2">
        <Button
          disabled={refresh !== "idle"}
          onClick={() => setRefresh("armed")}
          size="dense"
          variant="outline"
        >
          Refresh in 3 seconds
        </Button>
        <p aria-live="polite" className="text-muted-foreground text-xs">
          {refresh === "armed"
            ? "Drag Tasks now and keep holding."
            : refresh === "sent"
              ? "Refresh requested."
              : ""}
        </p>
      </div>
      <Dashboard />
    </div>
  );
}

/** Arm the refresh, then drag Tasks and hold until This week moves. Release to save against the refreshed layout. */
export const LayoutRefreshDuringDrag: Story = {
  parameters: {
    api: () => {
      let reads = 0;
      let saved: unknown = ARRANGED;
      return {
        "GET /api/dashboard/layout": () => {
          if (++reads === 2) {
            saved = {
              cards: ARRANGED.cards.map((cell) =>
                cell.ref === "week" ? { ...cell, row: 6 } : cell,
              ),
            };
          }
          return Response.json(saved);
        },
        "GET /api/plugins": PLUGINS_OFF,
        "GET /api/snapshot": BUSY,
        "PUT /api/dashboard/layout": async (request: Request) => {
          saved = await request.json();
          return Response.json(saved);
        },
      };
    },
  },
  render: () => <LayoutRefreshDashboard />,
};

/**
 * Cards reflow: the first card's grip moves it a row down with the keyboard, and the cards it passes glide to their new
 * cells instead of jumping (`layout="position"`, the layout spring; reduced motion snaps them).
 */
export const Reflow: Story = {
  parameters: {
    api: {
      "GET /api/dashboard/layout": ARRANGED,
      "GET /api/plugins": PLUGINS_OFF,
      "GET /api/snapshot": BUSY,
      "PUT /api/dashboard/layout": NEVER_ANSWERED,
    },
  },
  play: async ({ canvas, userEvent }) => {
    const [grip] = await canvas.findAllByRole("button", { name: /^Move or resize/u });
    grip?.focus();
    await userEvent.keyboard("{ArrowDown}{ArrowDown}");
  },
};
