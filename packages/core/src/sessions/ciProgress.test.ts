import type { CheckRun, LinkChecks } from "@overlord/api/client/types.gen";
import { zLinkChecks } from "@overlord/api/client/zod.gen";
import atlas from "@overlord/api/testing/fixtures/task-atlas.json";
import { describe, expect, it } from "vitest";
import { ciProgress, ciRunning } from "./ciProgress";

const T = 1_800_000_000;
const NOW = (T + 300) * 1000;

function run(name: string, state: CheckRun["state"], over: Partial<CheckRun> = {}): CheckRun {
  const started = state === "queued" ? null : T;
  const finished = state === "passed" || state === "failed" ? T + 90 : null;
  return { finished, name, started, state, usual: null, ...over };
}

function checks(runs: CheckRun[]): LinkChecks {
  return { fail: [], head: "h1", ignored: 0, pass: 0, pending: 0, runs };
}

describe("a link's CI progress", () => {
  it("formats Atlas Branch and Main CI independently without inventing an estimate", () => {
    const now = Date.parse(atlas.shared.as_of);
    const branch = ciProgress(zLinkChecks.parse(atlas.branch_reader.links[0]?.checks), now);
    const mainObservation = atlas.main_reader.links[0]?.trunk.find((ci) => ci.kind === "main");
    const main = ciProgress(zLinkChecks.parse(mainObservation?.checks), now);
    expect(branch).toMatchObject({
      count: "4/7",
      segments: ["passed", "passed", "passed", "passed", "running", "running", "queued"],
      left: null,
    });
    expect(main).toMatchObject({ count: "0/1", segments: ["running"], left: null });
    expect(atlas.main_while_waiting.topology_revision).toBe(atlas.shared.topology_revision);
  });

  it("still formats the exact Queue checks from the legacy owner reader", () => {
    const now = Date.parse(atlas.queue_while_waiting.as_of);
    const observation = atlas.queue_reader.links[0]?.trunk.find((ci) => ci.kind === "queue");
    if (!observation) throw new Error("Missing invented legacy Queue observation");
    const queue = zLinkChecks.parse(observation.checks);
    expect(observation.sha).toBe("cccccccccccccccccccccccccccccccccccccccc");
    expect(queue.head).toBe(observation.sha);
    expect(ciProgress(queue, now)).toEqual({
      count: "0/1",
      elapsed: "59s",
      failed: 0,
      left: null,
      lines: [
        {
          duration: "59s",
          name: "Synthetic owner-reader check",
          state: "running",
          usual: null,
          words: "running",
        },
      ],
      segments: ["running"],
      summary: "CI 0/1 done · 1 running · running 59s",
      verdict: "running",
    });
  });

  it("is nothing while no check was read", () => {
    expect(ciProgress(checks([]), NOW)).toBeNull();
    expect(ciRunning(checks([]))).toBe(false);
  });

  it("draws passed, failed, running then queued, counts the finished and times the longest running check", () => {
    const view = ciProgress(
      checks([
        run("web", "queued"),
        run("rust", "running", { started: T + 60 }),
        run("lint", "passed"),
        run("e2e", "running"),
        run("fmt", "passed"),
      ]),
      NOW,
    );
    expect(view?.segments).toEqual(["passed", "passed", "running", "running", "queued"]);
    expect(view?.lines.map((l) => l.name)).toEqual(["fmt", "lint", "e2e", "rust", "web"]);
    expect(view?.count).toBe("2/5");
    expect(view?.verdict).toBe("running");
    expect(view?.elapsed).toBe("5m");
    expect(view?.lines[0]?.duration).toBe("1m 30s");
    expect(view?.lines[4]?.duration).toBeNull();
    expect(view?.left).toBeNull();
    expect(view?.summary).toBe("CI 2/5 done · 2 passed, 2 running, 1 queued · running 5m");
  });

  it("tells the time left as the slowest unfinished job's remaining usual time, a queued job owing all of it", () => {
    const usual = 600;
    const running = [
      run("e2e", "running", { usual }),
      run("rust", "running", { started: T + 120, usual: 420 }),
    ];
    const view = ciProgress(checks([run("lint", "passed"), ...running]), NOW);
    expect(view?.left).toBe("~5m left");
    expect(view?.lines.map((l) => l.usual)).toEqual([null, "~5m left", "~4m left"]);
    expect(
      ciProgress(checks([...running, run("web", "running")]), NOW)?.left,
      "a job with no usual duration is left out",
    ).toBe("~5m left");
    expect(
      ciProgress(checks([...running, run("web", "queued", { usual: 900 })]), NOW)?.left,
      "a queued job has run nothing: it owes its whole usual duration",
    ).toBe("~15m left");
    expect(ciProgress(checks([run("web", "running")]), NOW)?.left).toBeNull();
    expect(ciProgress(checks([run("web", "queued", { usual })]), NOW)?.lines[0]?.usual).toBe(
      "usually 10m",
    );
  });

  it("says a check running past its usual time so, never a negative time left", () => {
    const view = ciProgress(checks([run("e2e", "running", { usual: 120 })]), NOW);
    expect(view?.left).toBe("past usual time");
    expect(view?.lines[0]?.usual).toBe("past its usual 2m");
  });

  it("settles red on a failure while others still run, and green once all passed", () => {
    const red = checks([run("lint", "failed"), run("e2e", "running", { usual: 600 })]);
    const failed = ciProgress(red, NOW);
    expect([failed?.verdict, failed?.elapsed, failed?.left, failed?.failed]).toEqual([
      "failed",
      null,
      null,
      1,
    ]);
    expect(ciRunning(red)).toBe(false);
    const green = checks([run("lint", "passed"), run("e2e", "passed")]);
    expect(ciProgress(green, NOW)?.summary).toBe("CI 2/2 done · 2 passed");
    expect(ciRunning(green)).toBe(false);
    expect(ciRunning(checks([run("lint", "passed"), run("e2e", "queued")]))).toBe(true);
  });
});
