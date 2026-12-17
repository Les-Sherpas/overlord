import type { Axis, ProcessesView } from "@overlord/api/client/types.gen";
import { locale } from "../i18n/language";
import { poolText } from "./pool.i18n";

/** overlordd counts the pool's CPU in millicores and its memory in MiB; the meters say cores and GiB. */
export const MILLICORES_PER_CORE = 1000;
export const MIB_PER_GIB = 1024;

/** `tenths / 10` with one decimal at most: `9.5`, `12`. */
function said(tenths: number): string {
  return new Intl.NumberFormat(locale(), { maximumFractionDigits: 1, useGrouping: false }).format(
    tenths / 10,
  );
}

/** `n / unit` in whole tenths. */
function tenthsOf(n: number, unit: number): number {
  return Math.round((n / unit) * 10);
}

/** Room left, `n / unit` with one decimal at most, rounded down: never said larger than it is (3.95 cores is 3.9). */
export function leftSaid(n: number, unit: number): string {
  return said(Math.floor((n * 10) / unit));
}

/** A price, `n / unit` with one decimal at most, rounded up: never said smaller than it is. */
export function needSaid(n: number, unit: number): string {
  return said(Math.ceil((n * 10) / unit));
}

/**
 * `values / unit` in whole tenths that add up to the tenths of their sum: each is rounded down, then the tenths short of
 * the rounded sum go to the largest remainders, so a list of parts and its total never disagree on screen.
 */
function tenthsSumming(values: readonly number[], unit: number): number[] {
  const exact = values.map((v) => (v / unit) * 10);
  const down = exact.map(Math.floor);
  const short = Math.round(exact.reduce((a, b) => a + b, 0)) - down.reduce((a, b) => a + b, 0);
  const byRemainder = exact
    .map((v, i) => ({ i, rest: v - Math.floor(v) }))
    .sort((a, b) => b.rest - a.rest || a.i - b.i);
  for (const { i } of byRemainder.slice(0, Math.max(0, short))) {
    down[i] = (down[i] ?? 0) + 1;
  }
  return down;
}

/** Where the pool's numbers come from, under the counts: measured, or estimated from each command's load and why. */
export function sourceText(source: ProcessesView["source"]): string {
  switch (source) {
    case "declared":
      return poolText("sourceDeclared");
    case "measured":
      return poolText("sourceMeasured");
    case "unsampled":
      return poolText("sourceUnsampled");
  }
}

/** One line of a meter's breakdown: what it counts, and its figure in the meter's units. */
export type PoolRow = { readonly label: string; readonly value: string };

/** One axis of the pool as a meter draws it: its figures in `word`'s units, the filled share and the breakdown. */
export type PoolMeter = {
  readonly inUse: string;
  readonly usable: string;
  readonly left: string;
  /** The filled share of the track, 0 to 1. */
  readonly share: number;
  /** The meter's bounds, in the axis's own units. */
  readonly max: number;
  readonly value: number;
  /** Whether what runs exceeds what the Mac leaves usable. */
  readonly over: boolean;
  /** What is in use, part by part: the parts add up to `inUse`. */
  readonly parts: readonly PoolRow[];
  /** The Mac's total, then what is kept free for macOS (negative): the two add up to `usable`. */
  readonly budget: readonly PoolRow[];
  /** Why `inUse` can run ahead of the Mac's own reading, said when the Mac is measured. */
  readonly note: string | null;
};

/**
 * What the Mac holds (measured when it can be, each process counted once), part by part, against what it has beside
 * macOS's reserve, and the room left for builds. `unit` is how many of the axis's own units (millicores, MiB) make one
 * of the meter's.
 */
export function poolMeter(axis: Axis, unit: number): PoolMeter {
  const usable = Math.max(0, axis.total - axis.reserve);
  const inUse = axis.sessions + axis.builds + axis.other;
  const [sessions = 0, builds = 0, other = 0] = tenthsSumming(
    [axis.sessions, axis.builds, axis.other],
    unit,
  );
  const total = tenthsOf(axis.total, unit);
  const usableTenths = tenthsOf(usable, unit);
  return {
    budget: [
      { label: poolText("onThisMac"), value: said(total) },
      { label: poolText("keptFree"), value: `−${said(total - usableTenths)}` },
    ],
    inUse: said(sessions + builds + other),
    left: leftSaid(axis.left, unit),
    max: Math.max(usable, inUse, 1),
    note: axis.measured === null ? null : poolText("note"),
    over: inUse > usable,
    parts: [
      { label: poolText("agentsWorking"), value: said(sessions) },
      { label: poolText("buildsFromQueue"), value: said(builds) },
      { label: poolText("otherApps"), value: said(other) },
    ],
    share: usable <= 0 ? 1 : Math.min(1, inUse / usable),
    usable: said(usableTenths),
    value: inUse,
  };
}
