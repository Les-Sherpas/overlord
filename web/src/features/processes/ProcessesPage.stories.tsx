import type { ProcessEntry, ProcessesView } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { fn } from "storybook/test";
import { NOW, withPage } from "../../../.storybook/app";
import { PROCESSES_VIEW, ProcessesPage } from "./ProcessesPage";

const PROJECT = "/test/workspace";

function entry(over: Partial<ProcessEntry> & Pick<ProcessEntry, "id">): ProcessEntry {
  return {
    session: "Ann",
    command: "bun test ./test",
    cwd: "/repo",
    footprint: { error: "", status: "ready" },
    load: "heavy",
    loadBy: null,
    position: 0,
    running: true,
    service: false,
    since: NOW - 60_000,
    ticket: { id: "BF", slug: "port-the-queue", title: "Port the queue" },
    untrackedBy: null,
    workspace: PROJECT,
    ...over,
  };
}

const axis = {
  sessions: 2250,
  builds: 4000,
  left: 2200,
  measured: 7800,
  other: 1750,
  reserve: 1800,
  total: 12000,
};

const BUSY: ProcessesView = {
  sessions: 9,
  cpu: axis,
  enabled: true,
  entries: [
    entry({ session: "Cleo", command: "cargo nextest run", id: "cleo", ticket: null }),
    entry({ command: "bun run build-storybook", id: "c", since: NOW - 240_000 }),
    entry({
      command: "biome check",
      footprint: { error: "", status: "pending" },
      id: "b",
      load: "light",
      position: 2,
      running: false,
    }),
    entry({
      session: "Bob",
      id: "a",
      position: 1,
      running: false,
      ticket: { id: "Q", slug: "storybook-refresh", title: "Storybook refresh" },
    }),
  ],
  // Bob's heavy build heads the queue: 4 cores against the 2.2 left.
  held: { axis: "cpu", id: "a", kind: "room", left: 2200, needs: 4000 },
  ram: {
    sessions: 6912,
    builds: 8192,
    left: 10036,
    measured: 18432,
    other: 4352,
    reserve: 7372,
    total: 36864,
  },
  source: "measured",
};

/** The page with its view held in state, as the route holds it in the URL. */
function Page({
  data,
  fallbacks,
}: {
  readonly data: ProcessesView;
  readonly fallbacks?: ReadonlyMap<string, ModelOverrideView>;
}) {
  const [view, setView] = useState(PROCESSES_VIEW);
  return (
    <ProcessesPage
      cancel={fn()}
      data={data}
      {...(fallbacks === undefined ? {} : { fallbacks })}
      force={fn()}
      hrefOf={() => "#"}
      now={NOW}
      onView={setView}
      open={fn()}
      project={PROJECT}
      untrack={fn()}
      view={view}
    />
  );
}

const meta = {
  args: { data: BUSY },
  component: Page,
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
  title: "Features/Processes/ProcessesPage",
} satisfies Meta<typeof Page>;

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
