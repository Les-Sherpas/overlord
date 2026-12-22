// The progress calibration's charts: `bun scripts/progress-charts.ts <extraction> <out> [<before> <after>]`, from
// `progress_extract`'s output and `progress_eval --json`'s reports. Every number drawn is a value of those files: nothing
// here estimates or fills a gap. SVG only, no dependency.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";

export interface Point {
  readonly t: number;
  readonly progress: number;
}

export interface Milestones {
  readonly start: number | null;
  readonly pr: number | null;
  readonly reviewed: number | null;
  readonly called: number | null;
  readonly merged: number | null;
  readonly closed: number | null;
}

export interface Ticket {
  readonly slug: string;
  readonly duration: number;
  readonly lines: number | null;
  readonly milestones: Milestones;
  readonly points: readonly Point[];
}

export interface Bucket {
  readonly claimed: number;
  readonly n: number;
  readonly mean_actual: number;
  readonly mae: number;
}

export interface Report {
  readonly candidate: string;
  readonly model: string;
  readonly n: number;
  readonly calibration: number;
  readonly plateau: number;
  readonly per_fixture: readonly { readonly progress: number; readonly actual_remaining: number }[];
}

const W = 720;
const H = 420;
const M = { b: 56, l: 64, r: 24, t: 44 };
const INK = "#1f2933";
const MUTED = "#7b8794";
const GRID = "#e4e7eb";
const ACCENT = "#2f6f8f";
const WARM = "#b5651d";

/** `n` rounded to `digits` decimals, trailing zeros dropped. */
function fixed(n: number, digits = 2): string {
  return String(Number(n.toFixed(digits)));
}

/** The median of a non-empty list; NaN for an empty one, which no chart here draws. */
export function median(values: readonly number[]): number {
  return medianSorted([...values].sort((a, b) => a - b));
}

function medianSorted(sorted: readonly number[]): number {
  const mid = Math.floor(sorted.length / 2);
  const hi = sorted[mid];
  const lo = sorted[mid - 1];
  if (hi === undefined) {
    return Number.NaN;
  }
  return sorted.length % 2 === 0 && lo !== undefined ? (lo + hi) / 2 : hi;
}

/** The share of a ticket's duration already spent at `t`, 0 to 1. */
export function elapsed(ticket: Ticket, t: number): number {
  const start = ticket.milestones.start;
  return start === null || ticket.duration <= 0
    ? 0
    : Math.min(1, Math.max(0, (t - start) / ticket.duration));
}

/** The first instant a ticket's series claims `progress` or more, if it ever does. */
export function firstAt(ticket: Ticket, progress: number): number | null {
  return ticket.points.find((p) => p.progress >= progress)?.t ?? null;
}

/** The share of a ticket's duration spent at or above `progress`: 0 when the series never reaches it. */
export function shareAbove(ticket: Ticket, progress: number): number {
  const t = firstAt(ticket, progress);
  return t === null ? 0 : 1 - elapsed(ticket, t);
}

function frame(title: string, subtitle: string, body: string): string {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}" font-family="ui-sans-serif, system-ui, sans-serif" font-size="12" role="img" aria-label="${title}">
<rect width="${W}" height="${H}" fill="#ffffff"/>
<text x="${M.l}" y="22" font-size="15" font-weight="600" fill="${INK}">${title}</text>
<text x="${M.l}" y="38" fill="${MUTED}">${subtitle}</text>
${body}
</svg>
`;
}

/** A linear map from a data range to a pixel range. */
function scale(d0: number, d1: number, p0: number, p1: number): (v: number) => number {
  return (v) => p0 + ((v - d0) / (d1 - d0)) * (p1 - p0);
}

function axes(
  x: (v: number) => number,
  y: (v: number) => number,
  xLabel: string,
  yLabel: string,
  yTicks: readonly number[],
  xTicks: readonly number[],
  percentY = true,
): string {
  const grid = yTicks
    .map(
      (v) =>
        `<line x1="${M.l}" x2="${W - M.r}" y1="${fixed(y(v))}" y2="${fixed(y(v))}" stroke="${GRID}"/><text x="${M.l - 8}" y="${fixed(y(v) + 4)}" text-anchor="end" fill="${MUTED}">${percentY ? `${Math.round(v * 100)}%` : fixed(v)}</text>`,
    )
    .join("");
  const ticks = xTicks
    .map(
      (v) =>
        `<text x="${fixed(x(v))}" y="${H - M.b + 18}" text-anchor="middle" fill="${MUTED}">${Math.round(v * 100)}%</text>`,
    )
    .join("");
  return `${grid}${ticks}<text x="${(M.l + W - M.r) / 2}" y="${H - 12}" text-anchor="middle" fill="${INK}">${xLabel}</text><text transform="translate(16 ${(M.t + H - M.b) / 2}) rotate(-90)" text-anchor="middle" fill="${INK}">${yLabel}</text>`;
}

/**
 * Claimed progress against the share of the ticket's wall clock elapsed, one thin line per closed ticket, and the median
 * of the claims in each tenth of the clock. The curve piles up against the 90% line long before the clock ends.
 */
export function curve(tickets: readonly Ticket[]): string {
  const x = scale(0, 1, M.l, W - M.r);
  const y = scale(0, 1, H - M.b, M.t);
  const lines = tickets
    .filter((t) => t.points.length > 1 && t.duration > 0)
    .map((t) => {
      const path = t.points
        .map((p, i) => `${i === 0 ? "M" : "L"}${fixed(x(elapsed(t, p.t)))} ${fixed(y(p.progress))}`)
        .join(" ");
      return `<path d="${path}" fill="none" stroke="${ACCENT}" stroke-opacity="0.18" stroke-width="1.2"/>`;
    })
    .join("");
  const medians = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9].flatMap((i) => {
    const claims = tickets.flatMap((t) =>
      t.points
        .filter((p) => {
          const e = elapsed(t, p.t);
          return e >= i / 10 && e < (i + 1) / 10;
        })
        .map((p) => p.progress),
    );
    return claims.length === 0 ? [] : [{ at: (i + 0.5) / 10, value: median(claims) }];
  });
  const median_ = medians
    .map((m, i) => `${i === 0 ? "M" : "L"}${fixed(x(m.at))} ${fixed(y(m.value))}`)
    .join(" ");
  const body = `${axes(x, y, "share of the ticket's wall clock elapsed", "progress claimed", [0, 0.25, 0.5, 0.75, 1], [0, 0.25, 0.5, 0.75, 1])}
<line x1="${M.l}" x2="${W - M.r}" y1="${fixed(y(0.9))}" y2="${fixed(y(0.9))}" stroke="${WARM}" stroke-dasharray="5 4"/>
<text x="${W - M.r - 4}" y="${fixed(y(0.9) - 6)}" text-anchor="end" fill="${WARM}">90%</text>
${lines}<path d="${median_}" fill="none" stroke="${INK}" stroke-width="2.4"/>`;
  return frame(
    "Claimed progress against elapsed wall clock",
    `${tickets.filter((t) => t.points.length > 1).length} closed tickets; the bold line is the median claim in each tenth of the clock`,
    body,
  );
}

/**
 * The calibration curve: for each tenth of claimed progress, the share of the clock that was really left, against the
 * share the claim implied (1 − claimed). A calibrated estimate sits on the diagonal; the bars are the observed mean and
 * the figure above each is the bucket's mean absolute error.
 */
export function calibration(buckets: readonly Bucket[]): string {
  const x = scale(0, 1, M.l, W - M.r);
  const y = scale(0, 1, H - M.b, M.t);
  const bar = (W - M.l - M.r) / 10 - 8;
  const bars = buckets
    .map((b) => {
      const left = x(b.claimed) + 4;
      return `<rect x="${fixed(left)}" y="${fixed(y(b.mean_actual))}" width="${fixed(bar)}" height="${fixed(y(0) - y(b.mean_actual))}" fill="${ACCENT}" fill-opacity="0.8"/>
<text x="${fixed(left + bar / 2)}" y="${fixed(Math.max(M.t + 8, y(b.mean_actual) - 18))}" text-anchor="middle" fill="${INK}">MAE ${fixed(b.mae)}</text>
<text x="${fixed(left + bar / 2)}" y="${fixed(Math.max(M.t + 20, y(b.mean_actual) - 5))}" text-anchor="middle" fill="${MUTED}">n=${b.n}</text>`;
    })
    .join("");
  const ideal = `M${fixed(x(0))} ${fixed(y(1))} L${fixed(x(1))} ${fixed(y(0))}`;
  const body = `${axes(x, y, "progress claimed (tenths)", "share of the wall clock really left", [0, 0.25, 0.5, 0.75, 1], [0, 0.25, 0.5, 0.75, 1])}${bars}
<path d="${ideal}" stroke="${WARM}" stroke-width="2" stroke-dasharray="6 4" fill="none"/>
<text x="${fixed(x(0.52))}" y="${fixed(y(0.52) - 10)}" text-anchor="middle" fill="${WARM}">calibrated: left = 1 − claimed</text>`;
  return frame(
    "Calibration: what the claim promised against what was left",
    "a bar under the dashed line means less time remained than the claim implied",
    body,
  );
}

const MILESTONES = [
  { key: "pr", label: "PR opened" },
  { key: "reviewed", label: "review approved" },
  { key: "called", label: "merge called" },
  { key: "merged", label: "merged" },
] as const;

/**
 * Where the facts that end the work fall on the clock, as the share of the ticket's duration elapsed at each (median,
 * with the quartiles), beside the clock share at the first 90% claim.
 */
export function milestones(tickets: readonly Ticket[]): string {
  const rows = [
    {
      label: "first 90% claim",
      values: tickets
        .map((t) => {
          const at = firstAt(t, 0.9);
          return at === null ? null : elapsed(t, at);
        })
        .filter((v): v is number => v !== null),
    },
    ...MILESTONES.map(({ key, label }) => ({
      label,
      values: tickets
        .map((t) => {
          const at = t.milestones[key];
          return at === null ? null : elapsed(t, at);
        })
        .filter((v): v is number => v !== null),
    })),
  ];
  const x = scale(0, 1, M.l + 190, W - M.r);
  const band = 44;
  const body = rows
    .map((r, i) => {
      const top = M.t + 20 + i * band;
      const label = `<text x="${M.l + 100}" y="${top + 16}" text-anchor="end" fill="${INK}">${r.label}</text>`;
      if (r.values.length === 0) {
        return `${label}<text x="${M.l + 104}" y="${top + 16}" fill="${MUTED}">no observations</text>`;
      }
      const sorted = r.values.sort((a, b) => a - b);
      function quartile(p: number): number {
        return sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))] ?? 0;
      }
      const mid = medianSorted(sorted);
      const midX = fixed(x(mid));
      return `${label}
<text x="${M.l + 104}" y="${top + 16}" fill="${MUTED}">${Math.round(mid * 100)}% · n=${sorted.length}</text>
<rect x="${fixed(x(quartile(0.25)))}" y="${top + 4}" width="${fixed(Math.max(2, x(quartile(0.75)) - x(quartile(0.25))))}" height="20" fill="${i === 0 ? WARM : ACCENT}" fill-opacity="0.35"/>
<line x1="${midX}" x2="${midX}" y1="${top}" y2="${top + 28}" stroke="${i === 0 ? WARM : ACCENT}" stroke-width="3"/>
`;
    })
    .join("");
  return frame(
    "Where the work ends on the clock",
    "share of the ticket's wall clock elapsed; the box spans the quartiles, the bar is the median",
    body,
  );
}

/** The mean share of the clock spent at 90% or more, by tercile of the pull request's changed lines. */
export function sizes(tickets: readonly Ticket[]): string {
  const sized = tickets
    .filter((t) => t.lines !== null && t.points.length > 1 && t.duration > 0)
    .sort((a, b) => (a.lines ?? 0) - (b.lines ?? 0));
  const third = Math.floor(sized.length / 3);
  const groups = [
    { label: "smallest third", part: sized.slice(0, third) },
    { label: "middle third", part: sized.slice(third, 2 * third) },
    { label: "largest third", part: sized.slice(2 * third) },
  ];
  const y = scale(0, 1, H - M.b, M.t);
  const slot = (W - M.l - M.r) / groups.length;
  const body = groups
    .map((g, i) => {
      const mean = g.part.reduce((s, t) => s + shareAbove(t, 0.9), 0) / Math.max(1, g.part.length);
      const left = M.l + i * slot + 40;
      const range = `${g.part[0]?.lines ?? 0}–${g.part.at(-1)?.lines ?? 0} lines`;
      return `<rect x="${fixed(left)}" y="${fixed(y(mean))}" width="${fixed(slot - 80)}" height="${fixed(y(0) - y(mean))}" fill="${ACCENT}" fill-opacity="0.8"/>
<text x="${fixed(left + (slot - 80) / 2)}" y="${fixed(y(mean) - 8)}" text-anchor="middle" fill="${INK}">${Math.round(mean * 100)}%</text>
<text x="${fixed(left + (slot - 80) / 2)}" y="${H - M.b + 18}" text-anchor="middle" fill="${INK}">${g.label}</text>
<text x="${fixed(left + (slot - 80) / 2)}" y="${H - M.b + 34}" text-anchor="middle" fill="${MUTED}">${range} · n=${g.part.length}</text>`;
    })
    .join("");
  const grid = [0, 0.25, 0.5, 0.75, 1]
    .map(
      (v) =>
        `<line x1="${M.l}" x2="${W - M.r}" y1="${fixed(y(v))}" y2="${fixed(y(v))}" stroke="${GRID}"/><text x="${M.l - 8}" y="${fixed(y(v) + 4)}" text-anchor="end" fill="${MUTED}">${Math.round(v * 100)}%</text>`,
    )
    .join("");
  return frame(
    "Share of the ticket's clock spent at 90% or more, by pull request size",
    "size is the most lines the ticket's pull request changed on any head",
    `${grid}${body}`,
  );
}

/** Before and after on the same fixtures: the two eval reports' calibration error and 90% plateau side by side. */
export function evalScores(before: Report, after: Report): string {
  const y = scale(0, 0.6, H - M.b, M.t);
  const slot = (W - M.l - M.r) / 2;
  const groups = [
    { label: "calibration error", a: before.calibration, b: after.calibration },
    { label: "90% plateau", a: before.plateau, b: after.plateau },
  ];
  const grid = [0, 0.15, 0.3, 0.45, 0.6]
    .map(
      (v) =>
        `<line x1="${M.l}" x2="${W - M.r}" y1="${fixed(y(v))}" y2="${fixed(y(v))}" stroke="${GRID}"/><text x="${M.l - 8}" y="${fixed(y(v) + 4)}" text-anchor="end" fill="${MUTED}">${fixed(v)}</text>`,
    )
    .join("");
  const bars = groups
    .map((g, i) => {
      const left = M.l + i * slot + 60;
      const w = (slot - 120) / 2 - 6;
      function one(v: number, dx: number, fill: string, name: string): string {
        return `<rect x="${fixed(left + dx)}" y="${fixed(y(v))}" width="${fixed(w)}" height="${fixed(y(0) - y(v))}" fill="${fill}" fill-opacity="0.85"/>
<text x="${fixed(left + dx + w / 2)}" y="${fixed(y(v) - 6)}" text-anchor="middle" fill="${INK}">${fixed(v)}</text>
<text x="${fixed(left + dx + w / 2)}" y="${H - M.b + 34}" text-anchor="middle" fill="${MUTED}">${name}</text>`;
      }
      return `${one(g.a, 0, WARM, "before")}${one(g.b, w + 12, ACCENT, "after")}<text x="${fixed(left + w + 6)}" y="${H - M.b + 18}" text-anchor="middle" fill="${INK}">${g.label}</text>`;
    })
    .join("");
  return frame(
    "Eval: the old instruction against the new one",
    `${before.n} and ${after.n} fixtures, ${after.model}; lower is better on both`,
    `${grid}${bars}`,
  );
}

/** Writes every chart `argv` asks for; returns the file names it wrote. */
export function main(argv: readonly string[]): string[] {
  const [extraction, out, before, after] = argv;
  if (extraction === undefined || out === undefined) {
    throw new Error(
      "usage: progress-charts <extraction.json> <out dir> [<before.json> <after.json>]",
    );
  }
  const data = JSON.parse(readFileSync(extraction, "utf8")) as {
    readonly tickets: readonly Ticket[];
    readonly summary: { readonly calibration: readonly Bucket[] };
  };
  mkdirSync(out, { recursive: true });
  const written: [string, string][] = [
    ["curve.svg", curve(data.tickets)],
    ["calibration.svg", calibration(data.summary.calibration)],
    ["milestones.svg", milestones(data.tickets)],
    ["sizes.svg", sizes(data.tickets)],
  ];
  if (before !== undefined && after !== undefined && existsSync(before) && existsSync(after)) {
    written.push([
      "eval.svg",
      evalScores(
        JSON.parse(readFileSync(before, "utf8")) as Report,
        JSON.parse(readFileSync(after, "utf8")) as Report,
      ),
    ]);
  }
  for (const [name, svg] of written) {
    writeFileSync(join(out, name), svg);
  }
  return written.map(([name]) => name);
}

if (import.meta.main) {
  console.log(main(process.argv.slice(2)).join("\n"));
}
