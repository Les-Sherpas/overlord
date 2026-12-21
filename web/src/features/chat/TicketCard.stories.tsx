import type { TableTicket, UpgradeStatus } from "@overlord/api/client/types.gen";
import { NO_VOCAB } from "@overlord/api/vocab";
import { ticketView, type UpgradeView, upgradeView } from "@overlord/core/chat/ticket-view";
import type { Decorator, Meta, StoryObj } from "@storybook/react-vite";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { TicketCardView, UpgradeCardView } from "./TicketCard";

/** A memory router on a chat page, so each ticket's chip links to its panel on the Sessions panel as in the app. */
const withRouter: Decorator = (Story) => {
  const root = createRootRoute();
  const page = createRoute({
    component: () => (
      <div className="w-[min(48rem,calc(100vw-2rem))]">
        <Story />
      </div>
    ),
    getParentRoute: () => root,
    path: "/",
  });
  const tasks = createRoute({ getParentRoute: () => root, path: "/tasks" });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/?project=%2Fperso%2Foverlord"] }),
    routeTree: root.addChildren([page, tasks]),
  });
  return <RouterProvider router={router} />;
};

const INSTALLED = "0.3.0";
const LATEST = "0.4.0";

/** A ticket as the snapshot lists it: open unless `closed`. */
function ticket(
  slug: string,
  id: string,
  title: string,
  closed: string | null = null,
): TableTicket {
  return {
    body: "",
    branch: null,
    closed,
    created: "2026-11-27T08:00:00Z",
    home: null,
    follows: null,
    id,
    level: "NONE",
    pane: null,
    links: [],
    project: null,
    all_merged: false,
    repo: null,
    session: "SoggyMeitner",
    slug,
    tab: null,
    title,
    worktree: null,
  };
}

const CLOSED_AT = "2026-11-27T09:23:00Z";
const FOOTPRINT = ticket(
  "process-footprint",
  "BI",
  "Footprint analysis: rank each repo's commands for the process queue",
);
const WEDGED = ticket(
  "resume-wedged-agent",
  "BK",
  "A paused-then-resumed agent ignores its prompts",
  CLOSED_AT,
);
const BACKUP = ticket(
  "backup-host-key",
  "BM",
  "Off-host backup fails every run: Host key verification failed to nas",
  CLOSED_AT,
);
const CATS = ticket("install-cats", "BG", "Install @spare-cycles/cats in the web app", CLOSED_AT);
const CITE = ticket(
  "cite-send-latency",
  "BJ",
  "A message with a citation takes too long to reach the agent",
);

const STATUS: UpgradeStatus = {
  check_error: null,
  checked_ts: 1_800_000_000,
  host_says: "Upgrade now installs the release on this server at once, with apt.",
  installs_now: true,
  log_tail: null,
  installed: INSTALLED,
  installed_commit: null,
  installed_why: null,
  last_requested_ts: null,
  latest: LATEST,
  notes_url: null,
  outcome: null,
  requested_ts: null,
  state: "available",
  target: LATEST,
  workspace: "/perso/overlord",
};
const SHIPPED = [CATS, CITE, WEDGED, BACKUP];
const SLUGS = SHIPPED.map((s) => s.slug);

const meta = {
  // The vocabulary's own terms, as a workspace with no stored words reads them.
  args: { vocab: NO_VOCAB },
  component: TicketCardView,
  decorators: [withRouter],
  title: "Organisms/Chat/TicketCard",
} satisfies Meta<typeof TicketCardView>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Open, its pull request linked. */
export const PullRequestOpen: Story = {
  args: {
    view: ticketView("process-footprint", [
      {
        ...FOOTPRINT,
        links: [
          {
            link: 1,
            repo: "les-sherpas/overlord",
            base: "main",
            branch: "feat/process-footprint",
            pr: 599,
            url: "https://github.com/Les-Sherpas/overlord/pull/599",
            state: "open",
            merge_sha: null,
            slot: null,
            slot_state: null,
            self_review: null,
            checks: { head: null, pass: 0, pending: 0, fail: [], ignored: 0, runs: [] },
            trunk: [],
          },
        ],
      },
    ]),
  },
};

/** Open, every pull request merged: its session closes it once the steps after the merge are done. */
export const PullRequestMerged: Story = {
  args: {
    view: ticketView("process-footprint", [
      {
        ...FOOTPRINT,
        all_merged: true,
        links: [
          {
            link: 1,
            repo: "les-sherpas/overlord",
            base: "main",
            branch: "feat/process-footprint",
            pr: 599,
            url: "https://github.com/Les-Sherpas/overlord/pull/599",
            state: "merged",
            merge_sha: "4f9c2d1a7b3e",
            slot: null,
            slot_state: null,
            self_review: null,
            checks: { head: null, pass: 0, pending: 0, fail: [], ignored: 0, runs: [] },
            trunk: [],
          },
        ],
      },
    ]),
  },
};

/** Closed: its session closed it. */
export const Closed: Story = {
  args: { view: ticketView("resume-wedged-agent", [WEDGED]) },
};

/** Open, no pull request yet. */
export const Draft: Story = {
  args: { view: ticketView("process-footprint", [FOOTPRINT]) },
};

/** A slug the workspace does not have: said, never guessed. */
export const UnknownTicket: Story = {
  args: { view: ticketView("process-footprnt", [FOOTPRINT]) },
};

const upgrade = (view: UpgradeView) => ({
  args: { view: ticketView("process-footprint", []) },
  render: () => <UpgradeCardView upgrade={() => undefined} view={view} vocab={NO_VOCAB} />,
});

/** Tickets waiting for an upgrade, with Upgrade… opening the footer's dialog. */
export const UpgradeWaiting: Story = upgrade(upgradeView(SLUGS, SHIPPED, STATUS, NO_VOCAB));

/** The upgrade running: no button, the app restarts when it is done. */
export const Upgrading: Story = upgrade(
  upgradeView(
    SLUGS,
    SHIPPED,
    { ...STATUS, requested_ts: 1_800_000_000, state: "running" },
    NO_VOCAB,
  ),
);

/** Installed and up to date. */
export const Upgraded: Story = upgrade(
  upgradeView(
    SLUGS,
    SHIPPED,
    { ...STATUS, installed: LATEST, state: "current", target: null },
    NO_VOCAB,
  ),
);

/** The upgrade failed: why, and Upgrade… to try again. */
export const UpgradeFailed: Story = upgrade(
  upgradeView(
    SLUGS,
    SHIPPED,
    { ...STATUS, outcome: "failed: build broke", state: "failed" },
    NO_VOCAB,
  ),
);
