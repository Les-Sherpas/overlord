import { describe, expect, it } from "vitest";
import { queueCounts, queueState, queueSummary, queueWords } from "./queue";

const entry = (running: boolean, service: boolean, untrackedBy: string | null = null) => ({
  running,
  service,
  untrackedBy,
});

describe("the queue's counts", () => {
  it("counts services and untracked runs apart from what runs and what waits", () => {
    expect(
      queueCounts([
        entry(true, false),
        entry(false, false),
        entry(false, false),
        entry(true, true),
        entry(true, false, "Ann"),
      ]),
    ).toEqual({ queued: 2, running: 1, services: 1, untracked: 1 });
  });

  it("never counts a waiting service as queued", () => {
    expect(queueCounts([entry(false, true)])).toEqual({
      queued: 0,
      running: 0,
      services: 1,
      untracked: 0,
    });
  });

  it("counts nothing in an empty queue", () => {
    expect(queueCounts([])).toEqual({ queued: 0, running: 0, services: 0, untracked: 0 });
  });

  it("says services and uncounted runs in plain words, only when there are some", () => {
    expect(queueSummary([entry(true, false)])).toBe("1 running · 0 queued");
    expect(queueSummary([entry(true, true), entry(true, true), entry(true, false, "u")])).toBe(
      "0 running · 0 queued · 2 services · 1 uncounted",
    );
    expect(queueSummary([])).toBe("no process running");
  });
});

const waiting = (position: number, since: number, id = `q${position}`) => ({
  id,
  position,
  running: false,
  service: false,
  since,
  untrackedBy: null,
});

describe("whether the queue is held", () => {
  it("says what the next in line needs and what is left, as the server's pass reports it, room rounded down", () => {
    const state = queueState(
      [waiting(2, 5000), waiting(1, 1000)],
      { axis: "cpu", id: "q1", kind: "room", left: 2250, needs: 4000 },
      41_000,
    );
    expect(state.headWaited).toBe(40_000);
    expect(queueWords(state)).toEqual({
      head: "Next in line has waited 40s",
      held: "Held: next in line needs 4 cores, 2.2 left",
    });
    // 3.95 cores left is not said as 4: a 4-core head would read as fitting.
    expect(
      queueWords(
        queueState(
          [waiting(1, 0)],
          { axis: "cpu", id: "q1", kind: "room", left: 3950, needs: 4000 },
          0,
        ),
      ).held,
    ).toBe("Held: next in line needs 4 cores, 3.9 left");
  });

  it("names memory in GiB, one core as one, and a held entry further back by its place", () => {
    const entries = [waiting(1, 0), waiting(2, 0)];
    expect(
      queueWords(
        queueState(entries, { axis: "ram", id: "q1", kind: "room", left: 4000, needs: 8192 }, 0),
      ).held,
    ).toBe("Held: next in line needs 8 GiB of memory, 3.9 GiB left");
    expect(
      queueWords(
        queueState(entries, { axis: "cpu", id: "q2", kind: "room", left: 500, needs: 1000 }, 0),
      ).held,
    ).toBe("Held: #2 in line needs 1 core, 0.5 left");
    expect(queueWords(queueState(entries, { id: "q1", kind: "unread" }, 0)).held).toBe(
      "Held: can't read the records of who asked for next in line",
    );
  });

  it("is not held when the server says the queue moves, even with no room left", () => {
    const state = queueState([{ ...waiting(0, 0), running: true }], null, 1000);
    expect(state).toEqual({ headWaited: null, held: null });
    expect(queueWords(state)).toEqual({ head: null, held: null });
    expect(queueWords(queueState([waiting(1, 0)], null, 1000)).held).toBeNull();
  });

  it("does not count a waiting service or an untracked entry as the head of the queue", () => {
    const state = queueState(
      [
        { ...waiting(0, 0), service: true },
        { ...waiting(0, 0), untrackedBy: "user" },
      ],
      null,
      9000,
    );
    expect(state.headWaited).toBeNull();
  });
});
