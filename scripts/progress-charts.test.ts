import { describe, expect, test as it } from "bun:test";
import {
  calibration,
  curve,
  elapsed,
  evalScores,
  firstAt,
  median,
  milestones,
  shareAbove,
  sizes,
  type Ticket,
} from "./progress-charts.ts";

/** A ticket from 0 to 600 s, its pull request at 480, reviewed at 510, merged at 600, closed at 660. */
function ticket(points: readonly [number, number][], closed = 660): Ticket {
  return {
    slug: "t",
    duration: closed,
    lines: 100,
    milestones: { start: 0, pr: 480, reviewed: 510, called: null, merged: 600, closed },
    points: points.map(([t, progress]) => ({ t, progress })),
  };
}

const SVG = /^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg"/u;
const ZERO_GRIDLINE = /<line\b[^>]* y1="(?<baseline>[^"]+)"[^>]*>\s*<text\b[^>]*>0<\/text>/u;
const DATA_BAR = /<rect\b(?=[^>]* y="(?<top>[^"]+)")(?=[^>]* height="(?<height>[^"]+)")[^>]*>/gu;

describe("the series' arithmetic", () => {
  it("measures the elapsed share and the first claim at a level", () => {
    const t = ticket([
      [60, 0.1],
      [300, 0.5],
      [540, 0.9],
    ]);
    expect(elapsed(t, 330)).toBe(0.5);
    expect(elapsed(t, -10)).toBe(0);
    expect(firstAt(t, 0.9)).toBe(540);
    expect(firstAt(t, 0.95)).toBeNull();
    expect(shareAbove(t, 0.9)).toBeCloseTo(120 / 660, 9);
    expect(shareAbove(t, 0.95)).toBe(0);
  });

  it("takes the mean of the middle pair for an even count", () => {
    expect(median([3, 1, 2])).toBe(2);
    expect(median([4, 2])).toBe(3);
    expect(median([])).toBeNaN();
  });
});

describe("the charts", () => {
  it("draws one path per ticket with a series and a bold median line", () => {
    const svg = curve([
      ticket([
        [60, 0.1],
        [300, 0.5],
      ]),
      ticket([
        [60, 0.4],
        [540, 0.9],
      ]),
    ]);
    expect(svg).toMatch(SVG);
    expect(svg.match(/stroke-opacity="0.18"/gu)).toHaveLength(2);
    expect(svg).toContain("90%");
  });

  it("draws a bar per calibration bucket and names a MAE for each", () => {
    const svg = calibration([{ claimed: 0.9, n: 7, mean_actual: 0.3, mae: 0.2 }]);
    expect(svg).toMatch(SVG);
    expect(svg).toContain("MAE 0.2");
    expect(svg).toContain("n=7");
    expect(svg).toContain("under the dashed line means less time remained");
  });

  it("shows elapsed time for each observed milestone", () => {
    const svg = milestones([ticket([[540, 0.9]])]);
    expect(svg).toMatch(SVG);
    expect(svg).toContain("first 90% claim");
    // The claim lands at 540 s of the 660 s clock (82%), after the pull request at 480 s (73%).
    expect(svg).toContain("82% · n=1");
    expect(svg).toContain("73% · n=1");
  });

  it("does not plot an unobserved event as a zero-time milestone", () => {
    const sample = ticket([[0, 0.9]]);
    const svg = milestones([
      { ...sample, milestones: { ...sample.milestones, pr: null, reviewed: null, merged: null } },
    ]);
    expect(svg).toContain("0% · n=1");
    expect(svg.match(/no observations/gu)).toHaveLength(4);
    expect(svg.match(/stroke-width="3"/gu)).toHaveLength(1);
    expect(svg).not.toContain("NaN");
  });

  it("splits the tickets into terciles by changed lines", () => {
    const tickets = [1, 2, 3, 4, 5, 6].map((lines) => ({ ...ticket([[540, 0.9]]), lines }));
    const svg = sizes(tickets);
    expect(svg).toMatch(SVG);
    expect(svg).toContain("smallest third");
    expect(svg).toContain("largest third");
  });
});

describe("the eval chart", () => {
  function report(calibrationError: number, plateau: number) {
    return {
      candidate: "synthetic",
      model: "synthetic",
      n: 1,
      calibration: calibrationError,
      plateau,
      per_fixture: [],
    };
  }

  it("draws both eval arms from their reports", () => {
    const svg = evalScores(report(0.3, 0.08), report(0.24, 0.03));
    expect(svg).toMatch(SVG);
    expect(svg).toContain("0.3");
    expect(svg).toContain("0.03");
  });

  it("ends all eval bars at the zero gridline", () => {
    const svg = evalScores(report(0.3, 0.15), report(0.15, 0.45));
    const baseline = Number(ZERO_GRIDLINE.exec(svg)?.groups?.["baseline"]);
    expect(Number.isFinite(baseline)).toBe(true);
    // The full-frame background has no y coordinate; the data rectangles do.
    const bars = [...svg.matchAll(DATA_BAR)];
    expect(bars).toHaveLength(4);
    for (const { groups } of bars) {
      expect(Number(groups?.["top"]) + Number(groups?.["height"])).toBeCloseTo(baseline, 1);
    }
  });
});
