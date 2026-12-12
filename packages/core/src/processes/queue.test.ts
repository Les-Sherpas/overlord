import { describe, expect, it } from "vitest";
import { queueCounts } from "./queue";

const entry = (running: boolean, service: boolean, untrackedBy: string | null = null) => ({
  running,
  service,
  untrackedBy,
});

describe("the queue's counts", () => {
  it("counts a tracked process running, one waiting queued, and a service or an untracked process long-running", () => {
    expect(
      queueCounts([
        entry(true, false),
        entry(false, false),
        entry(false, false),
        entry(true, true),
        entry(true, false, "Ann"),
      ]),
    ).toEqual({ longRunning: 2, queued: 2, running: 1 });
  });

  it("never counts a waiting service as queued", () => {
    expect(queueCounts([entry(false, true)])).toEqual({ longRunning: 1, queued: 0, running: 0 });
  });

  it("counts nothing in an empty queue", () => {
    expect(queueCounts([])).toEqual({ longRunning: 0, queued: 0, running: 0 });
  });
});
