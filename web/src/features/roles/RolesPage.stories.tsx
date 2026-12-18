import type { Snapshot } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { fn } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { ROLES_VIEW, RolesPage } from "./RolesPage";

const NOW = 1_800_000_020_000;

/** The page with its view held in state, as the route holds it in the URL. */
function Page({ snapshot }: { readonly snapshot: Snapshot }) {
  const [view, setView] = useState(ROLES_VIEW);
  return (
    <RolesPage
      hrefOf={() => "#"}
      now={NOW}
      onView={setView}
      open={fn()}
      project="/test/workspace"
      snapshot={snapshot}
      view={view}
    />
  );
}

const meta = {
  args: { snapshot: snapshotOf(fixture) },
  component: Page,
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
  title: "Features/Roles/RolesPage",
} satisfies Meta<typeof Page>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};

/** The fixture with every open ticket's watcher replaced by `watcher`. */
function withWatchers(watcher: object): Snapshot {
  const subjects = fixture.table.subjects.map((t) =>
    t.closed === null && t.watcher !== undefined ? { ...t, watcher } : t,
  );
  return snapshotOf({ ...fixture, table: { ...fixture.table, subjects } });
}

/** Every watcher failing on the same model error: the summary says since when, each line says the error verbatim. */
export const WatchersFailing: Story = {
  args: {
    snapshot: withWatchers({
      error: "Mimic POST http://127.0.0.1:7390/v1/messages answered 500 api_error: internal error",
      held: false,
      last_ok: "2027-01-15T07:08:00Z",
      stale: true,
      state: null,
    }),
  },
};

/** Every watcher reading cleanly: the summary says all ok and nothing on the row asks for the eye. */
export const WatchersHealthy: Story = {
  args: {
    snapshot: withWatchers({
      error: null,
      held: false,
      last_ok: "2027-01-15T07:59:40Z",
      stale: false,
      state: null,
    }),
  },
};

const TARGET = {
  base: "main",
  default_base: "main",
  off_default: false,
  repo: "Les-Sherpas/overlord",
};

/** The self-review a slot's holder recorded on its head. */
const SELF_REVIEW = {
  findings: 0,
  session: "Ann",
  sha: "6df827ff3a1c9d0b2e4f5a6b7c8d9e0f1a2b3c4d",
  summary: "Nothing found.",
  tool: "omp-review",
  ts: 1_768_464_000,
} as const;

function slot(n: number, over: object) {
  return {
    ...TARGET,
    age_seconds: 0,
    areas: ["crates/overlord/src/merge"],
    carried_by: null,
    carries: [],
    checks: { fail: [], head: null, ignored: 0, pass: 0, pending: 0, runs: [] },
    depends: [],
    eta_minutes: null,
    expires: null,
    head: "6df827ff",
    landed: null,
    position: null,
    pr: null,
    self_review: null,
    session: "Ann",
    size: "small",
    slot: n,
    slug: `item-${n}`,
    state: "ready",
    train: null,
    train_state: null,
    waiting: "",
    ...over,
  };
}

/** The merge queue as a board: one slot called, one ready behind it, one preparing, one ordered with no pull request yet, and two riding a declared train. */
export const MergeBoard: Story = {
  args: {
    snapshot: snapshotOf({
      ...fixture,
      status: {
        ...fixture.status,
        merge_slots: [
          slot(452, {
            state: "called",
            expires: "2027-01-15T08:20:00Z",
            pr: 910,
            position: 1,
            self_review: SELF_REVIEW,
            session: "Bob",
          }),
          slot(453, {
            pr: 912,
            position: 2,
            size: "medium",
            waiting: "after #452: both touch crates/overlord/src/merge",
          }),
          slot(454, {
            eta_minutes: 12,
            pr: 913,
            session: "Cleo",
            state: "preparing",
            waiting: "its gate is not green yet",
          }),
          slot(455, {
            eta_minutes: 45,
            session: "Dan",
            size: "large",
            state: "ordered",
            waiting: "its pull request does not exist yet",
          }),
          carriage(316, {}),
          carriage(317, {}),
        ],
        merge_trains: [
          {
            base: "main",
            carries: [316, 317],
            created: "2027-01-15T07:30:00Z",
            driver: "Ann",
            id: 3,
            note: null,
            pr: null,
            repo: "acme/acme-flock",
            slot: null,
            stale: false,
            state: "assembling",
            waiting: "the train's pull request from Ann",
          },
        ],
        sessions: [
          ...fixture.status.sessions,
          {
            agent: "overlord",
            bound: true,
            home: "Orla",
            instance: null,
            last_activity: "2027-01-15T07:58:00Z",
            model: "anthropic/claude-opus-5-5:high",
            name: "Orla",
            pane: "Orla",
            pane_gone: false,
            profile: "orchestrator",
            status: "working",
          },
        ],
      },
    }),
  },
};

const ORCHESTRATOR = {
  agent: "overlord",
  bound: true,
  home: "Orla",
  instance: null,
  last_activity: "2027-01-15T07:58:00Z",
  model: "anthropic/claude-opus-5-5:high",
  name: "Orla",
  pane: "Orla",
  pane_gone: false,
  profile: "orchestrator",
  status: "working",
};

function carriage(pr: number, over: object) {
  return slot(pr - 300, {
    base: "main",
    pr,
    repo: "acme/acme-flock",
    self_review: SELF_REVIEW,
    train: 3,
    train_state: "assembling",
    ...over,
  });
}

/** A train declared by its driver before its own pull request exists: `assembling`, its carried pull requests under it. */
export const DeclaredTrainWithoutPullRequest: Story = {
  args: {
    snapshot: snapshotOf({
      ...fixture,
      status: {
        ...fixture.status,
        merge_slots: [316, 317, 318].map((pr) => carriage(pr, {})),
        merge_trains: [
          {
            base: "main",
            carries: [316, 317, 318],
            created: "2027-01-15T07:30:00Z",
            driver: "Ann",
            id: 3,
            note: null,
            pr: null,
            repo: "acme/acme-flock",
            slot: null,
            stale: false,
            state: "assembling",
            waiting: "the train's pull request from Ann",
          },
        ],
        sessions: [...fixture.status.sessions, ORCHESTRATOR],
      },
    }),
  },
};

/** A declared train whose driver is gone, beside a live train: one carriage landed by patch while its own pull request stays open. */
export const StaleAndLiveTrains: Story = {
  args: {
    snapshot: snapshotOf({
      ...fixture,
      status: {
        ...fixture.status,
        merge_slots: [
          carriage(316, {}),
          carriage(317, {
            carried_by: 322,
            landed: { at: "2027-01-15T07:58:13Z", sha: "17d559938", train: 322 },
            state: "merged",
            train: 4,
            train_state: "merged",
          }),
          carriage(318, { carried_by: 322, train: 4, train_state: "live" }),
          {
            ...carriage(322, { train: null, train_state: null }),
            carries: [318],
            state: "ready",
          },
        ],
        merge_trains: [
          {
            base: "main",
            carries: [316],
            created: "2027-01-15T06:30:00Z",
            driver: "Bob",
            id: 3,
            note: null,
            pr: null,
            repo: "acme/acme-flock",
            slot: null,
            stale: true,
            state: "assembling",
            waiting:
              "its driver Bob is gone: `merge train end --id 3` gives what it carries back to the queue",
          },
          {
            base: "main",
            carries: [318],
            created: "2027-01-15T07:00:00Z",
            driver: "Ann",
            id: 4,
            note: null,
            pr: 322,
            repo: "acme/acme-flock",
            slot: 22,
            stale: false,
            state: "live",
            waiting: "its own merge slot: review, then the orchestrator's call",
          },
        ],
        sessions: [...fixture.status.sessions, ORCHESTRATOR],
      },
    }),
  },
};
