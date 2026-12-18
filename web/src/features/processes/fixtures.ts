import type { ProcessEntry, ProcessesView } from "@overlord/api/client/types.gen";
import { NOW } from "../../../.storybook/app";

export const PROJECT = "/test/workspace";

/** A process entry of the queue, `over` its differences. */
export function entry(over: Partial<ProcessEntry> & Pick<ProcessEntry, "id">): ProcessEntry {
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

/** One axis of the host's budget, in thousandths of a core. */
export const axis = {
  sessions: 2250,
  builds: 4000,
  left: 2200,
  measured: 7800,
  other: 1750,
  reserve: 1800,
  total: 12000,
};

/** A busy queue: two running, two queued, Bob's heavy build held for room. */
export const BUSY: ProcessesView = {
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
