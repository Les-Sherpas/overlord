import type { ProcessesView } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ComponentProps, useState } from "react";
import { fn } from "storybook/test";
import { NOW, withPage } from "../../../.storybook/app";
import { axis, BUSY, entry, PROJECT } from "./fixtures";
import { PROCESSES_VIEW, ProcessesPage } from "./ProcessesPage";

/** The page with its view held in state, as the route holds it in the URL. */
function Held(props: ComponentProps<typeof ProcessesPage>) {
  const [view, setView] = useState(props.view);
  return <ProcessesPage {...props} onView={setView} view={view} />;
}

const meta = {
  args: {
    cancel: fn(),
    data: BUSY,
    force: fn(),
    hrefOf: () => "#",
    now: NOW,
    onView: fn(),
    open: fn(),
    project: PROJECT,
    removeQueued: fn(),
    untrack: fn(),
    view: PROCESSES_VIEW,
  },
  component: ProcessesPage,
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
  render: (args) => <Held {...args} />,
  title: "Pages/Processes/ProcessesPage",
} satisfies Meta<typeof ProcessesPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Two running, two queued in admission order. */
export const Busy: Story = {};

export const Empty: Story = { args: { data: { ...BUSY, entries: [], held: null } } };

/** Declared services and an untracked run in their own groups, never holding a slot. */
export const Services: Story = {
  args: {
    data: {
      ...BUSY,
      held: null,
      entries: [
        entry({
          command: "FAKE_API_PORT=17491 FAKE_WEB_PORT=5174 bun e2e/fake/run.ts busy",
          id: "srv",
          load: "none",
          running: false,
          service: true,
          ticket: { id: "Q", slug: "storybook-refresh", title: "Storybook refresh" },
        }),
        entry({
          command: "cargo test -p overlord-db",
          id: "u",
          load: "heavy",
          untrackedBy: "user",
        }),
      ],
    },
  },
};

/** The processing queue turned off: everything runs at once. */
export const Disabled: Story = {
  args: { data: { ...BUSY, enabled: false, entries: [], held: null } },
};

/** The queue off, a service still running: the card explains, and the service stays listed below it. */
export const DisabledServices: Story = {
  args: {
    data: {
      ...BUSY,
      enabled: false,
      held: null,
      entries: [
        entry({
          command: "FAKE_API_PORT=17491 FAKE_WEB_PORT=5174 bun e2e/fake/run.ts busy",
          id: "srv",
          load: "none",
          running: false,
          service: true,
        }),
      ],
    },
  },
};

/** Docker and other apps hold most of the Mac: little is left for builds, and the meters run over. */
export const BusyMac: Story = {
  args: {
    data: {
      ...BUSY,
      cpu: { ...axis, left: 0, measured: 11_000, other: 5000 },
      held: { axis: "cpu", id: "a", kind: "room", left: 0, needs: 4000 },
      ram: { ...BUSY.ram, left: 0, measured: 31_000, other: 15_000 },
    },
  },
};

/** The Mac's load could not be read: the pool counts declared loads only, and says so. */
export const Unsampled: Story = {
  args: {
    data: {
      ...BUSY,
      cpu: { ...axis, left: 3950, measured: null, other: 0 },
      // 3.95 cores left, said 3.9: the 4-core head does not fit.
      held: { axis: "cpu", id: "a", kind: "room", left: 3950, needs: 4000 },
      ram: { ...BUSY.ram, left: 14_388, measured: null, other: 0 },
      source: "unsampled",
    },
  },
};

/**
 * A full afternoon: three running, a queue of seven behind them, a service, an untracked run, long commands and paths,
 * a session with no task, a build whose footprint is still being measured and one whose measure failed.
 */
const CROWDED: ProcessesView = {
  ...BUSY,
  // The first in line, a heavy clippy, needs 4 cores against the 2.2 left.
  held: { axis: "cpu", id: "q0", kind: "room", left: 2200, needs: 4000 },
  entries: [
    entry({
      command: "cargo nextest run --workspace --no-fail-fast",
      id: "r1",
      since: NOW - 754_000,
    }),
    entry({
      command:
        "bun run build-storybook --output-dir /test/workspace/.worktrees/flimsy-carson/web/storybook-static",
      cwd: "/test/workspace/.worktrees/flimsy-carson/web",
      id: "r2",
      load: "medium",
      session: "worker-fix-login",
      since: NOW - 95_000,
      ticket: {
        id: "LOGIN",
        slug: "fix-the-login-redirect-loop",
        title: "Fix the login redirect loop after a cookie refresh",
      },
    }),
    entry({ command: "just test", id: "r3", session: "Cleo", since: NOW - 8_000, ticket: null }),
    ...[
      "cargo clippy --locked --workspace --all-targets -- -D warnings",
      "bunx vitest run --project unit --project packages",
      "cargo build --release -p overlord",
      "bun run typecheck",
      "just coverage",
      "cargo test -p overlord-db migrations",
      "bun run lint",
    ].map((command, i) =>
      entry({
        command,
        footprint:
          i === 2
            ? { error: "", status: "pending" }
            : i === 4
              ? { error: "the sampler timed out after 30s", status: "failed" }
              : { error: "", status: "ready" },
        id: `q${i}`,
        load: i % 3 === 0 ? "heavy" : "medium",
        position: i + 1,
        running: false,
        session: ["Bob", "Cy", "Dee", "Bob", "Eve", "Cy", "Ann"][i] ?? "Ann",
        since: NOW - (i + 1) * 40_000,
      }),
    ),
    entry({
      command: "FAKE_API_PORT=17491 FAKE_WEB_PORT=5174 bun e2e/fake/run.ts busy",
      id: "srv",
      load: "none",
      running: false,
      service: true,
      ticket: { id: "Q", slug: "storybook-refresh", title: "Storybook refresh" },
    }),
    entry({ command: "cargo test -p overlord-db", id: "u", load: "heavy", untrackedBy: "user" }),
  ],
};

export const Crowded: Story = { args: { data: CROWDED } };

/** The crowded queue on a phone, in the dark. */
export const CrowdedOnAPhoneDark: Story = {
  args: { data: CROWDED },
  globals: { theme: "dark", viewport: { value: "mobile1" } },
};

/** A queued build whose session runs on the provider fallback: the queue says so under it. */
export const OnFallback: Story = {
  args: {
    data: CROWDED,
    fallbacks: new Map([
      [
        "Bob",
        {
          back: "anthropic/claude-opus-4-1",
          configured: "anthropic/claude-opus-4-1",
          model: "openai/gpt-5",
          reason: "Anthropic rate-limited the account",
          session: "Bob",
          since: "2027-01-15T08:20:00Z",
          slug: null,
        },
      ],
    ]),
  },
};
