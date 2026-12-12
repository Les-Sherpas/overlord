import type { Axis, ProcessesView } from "@overlord/api/client/types.gen";

/** overlordd counts the pool's CPU in millicores and its memory in MiB; the meters say cores and GiB. */
export const MILLICORES_PER_CORE = 1000;
export const MIB_PER_GIB = 1024;

/** `n / unit` with one decimal at most: `9.5`, `12`. */
function tenths(n: number, unit: number): string {
  const v = Math.round((n / unit) * 10) / 10;
  return Number.isInteger(v) ? String(v) : v.toFixed(1);
}

/** Where the pool's numbers come from, under the counts: measured, or declared loads only and why. */
export const SOURCE: Record<ProcessesView["source"], string> = {
  declared: "Declared loads only",
  measured: "Measured on this Mac",
  unsampled: "Mac's load unread: declared loads only",
};

/** One axis of the pool as a meter draws it: its figures in `word`'s units, the filled share and the hover breakdown. */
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
  /** What the Mac holds (measured when it can be), against what it has beside macOS's reserve, and the room left. */
  readonly breakdown: string;
};

/**
 * What the Mac holds (measured when it can be, each process counted once), against what it has beside macOS's reserve,
 * and the room left for builds. `unit` is how many of the axis's own units (millicores, MiB) make one of `word`'s.
 */
export function poolMeter(axis: Axis, unit: number, word: string): PoolMeter {
  const usable = Math.max(0, axis.total - axis.reserve);
  const inUse = axis.sessions + axis.builds + axis.other;
  const parts = [
    `${tenths(axis.total, unit)} ${word} on this Mac`,
    ...(axis.measured === null
      ? []
      : [`${tenths(axis.measured, unit)} measured in use (builds just started count in full)`]),
    `${tenths(axis.reserve, unit)} kept for macOS`,
    `${tenths(axis.other, unit)} the rest of the Mac: macOS, apps, work outside the queue`,
    `${tenths(axis.sessions, unit)} held by working agents`,
    `${tenths(axis.builds, unit)} the queue's builds`,
    `${tenths(axis.left, unit)} left for builds`,
  ];
  return {
    breakdown: parts.join(" · "),
    inUse: tenths(inUse, unit),
    left: tenths(axis.left, unit),
    max: Math.max(usable, inUse, 1),
    over: inUse > usable,
    share: usable <= 0 ? 1 : Math.min(1, inUse / usable),
    usable: tenths(usable, unit),
    value: inUse,
  };
}
