/**
 * Mimic's status line, its pure half: vendored from acme/mimic
 * (`mimic-status.ts` under `crates/proxyd/assets`) at af9d5453 (`Status`, `Part`, `Tint`, `BLUE`, `gauge`, `resetTint`,
 * `countdown`, `parts`), so the usage bar says what Mimic's own line says, word for word. Changed only where this tree's lint
 * asks (no non-null assertion, braces, formatting); change Mimic first, then copy the change here.
 */

const HOUR_MS = 3_600_000;
/** Under this risk the model's outlook says nothing. */
const RISK_FLOOR = 0.15;
/** Under this the reset countdown turns blue. */
const RESET_NEAR_MS = HOUR_MS;
/** Under this it animates. */
const RESET_IMMINENT_MS = 60_000;

export type Color = "text" | "muted" | "dim" | "success" | "warning" | "error";
export type Rgb = { r: number; g: number; b: number };
/** A theme colour, a fixed colour, or an animation: hues cycling across the text, or grey shades rolling over it. */
export type Tint = Color | Rgb | "rainbow" | "wave";
export type Part = { text: string; color: Tint };

const BLUE: Rgb = { r: 77, g: 148, b: 255 };

function hsl(hue: number, s: number, l: number): Rgb {
  const k = (n: number): number => (n + hue / 30) % 12;
  const a = s * Math.min(l, 1 - l);
  const f = (n: number): number =>
    Math.round(255 * (l - a * Math.max(-1, Math.min(k(n) - 3, 9 - k(n), 1))));
  return { r: f(0), g: f(8), b: f(4) };
}

/** The share-left colour: green with the week untouched, through yellow, to red with it spent. */
function gauge(usedPct: number): Rgb {
  const used = Math.min(100, Math.max(0, usedPct));
  return hsl(120 * (1 - used / 100), 0.7, 0.5);
}

/** The reset countdown's colour: muted while far, blue within the hour, animated in the last minute. */
function resetTint(ms: number): Tint {
  if (ms < RESET_IMMINENT_MS) {
    return "rainbow";
  }
  return ms < RESET_NEAR_MS ? BLUE : "muted";
}

/** The fields of proxyd's `/status` this line reads. */
export type Status = {
  proxyRunning: boolean;
  restoring?: boolean | undefined;
  poolLocked?: boolean | undefined;
  fallbackReady?: boolean | undefined;
  usage?:
    | {
        pool: {
          usedPct: number;
          nextResetAt: number | null;
          approx: boolean;
          staleSince: number | null;
        };
        projection: {
          state: "ready" | "waiting" | "stale" | "collecting" | "no-reset";
          usedPctAtReset: number | null;
          at: number | null;
        };
        pace: { short: number | null; sustainable: number | null };
        lockout: { at: number; back: number | null } | null;
        prediction?:
          | {
              state: "learning" | "ready";
              pLockout: number | null;
              atP10: number | null;
              atP50: number | null;
              atP90: number | null;
              forHoursP50: number | null;
            }
          | null
          | undefined;
      }
    | null
    | undefined;
};

/** Realm's countdown, as the menu writes it: "<1m", "45m", "3h 45m", "2d 4h". */
export function countdown(ms: number): string {
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 1) {
    return "<1m";
  }
  if (minutes < 60) {
    return `${minutes}m`;
  }
  const hours = Math.floor(minutes / 60);
  if (hours < 24) {
    return `${hours}h ${minutes % 60}m`;
  }
  return `${Math.floor(hours / 24)}d ${hours % 24}h`;
}

function head(status: Status): Part {
  if (status.poolLocked) {
    return status.fallbackReady
      ? { text: "mimic locked, fallback ready", color: "warning" }
      : { text: "mimic locked", color: "error" };
  }
  return { text: "mimic", color: "success" };
}

/** The pace, against the sustainable one when the short pace is over it. */
function pacePart(short: number, sustainable: number | null): Part {
  return sustainable !== null && sustainable > 0 && short > sustainable
    ? {
        text: `${short.toFixed(1)}× pace, keep under ${sustainable.toFixed(1)}×`,
        color: "warning",
      }
    : { text: `${short.toFixed(1)}× pace`, color: "muted" };
}

type Usage = NonNullable<Status["usage"]>;

/** A ready model names a lockout from 15% risk and replaces realm's; without it, realm's lockout stands. */
function lockoutPart(usage: Usage, now: number): Part {
  const { lockout, prediction } = usage;
  const ready = prediction?.state === "ready" ? prediction : null;
  const risk = ready?.pLockout ?? 0;
  const lockoutText = (at: number, length: string): string =>
    `lockout in ${countdown(at - now)}${length === "" ? "" : ` for ${length}`}`;
  if (ready) {
    if (risk >= RISK_FLOOR && ready.atP50 !== null) {
      const length = ready.forHoursP50 === null ? "" : countdown(ready.forHoursP50 * HOUR_MS);
      return {
        text: `${lockoutText(ready.atP50, length)} (${Math.round(risk * 100)}%)`,
        color: "warning",
      };
    }
    return { text: "no lockout", color: "muted" };
  }
  if (lockout) {
    const length = lockout.back === null ? "" : countdown(lockout.back - lockout.at);
    return { text: lockoutText(lockout.at, length), color: "warning" };
  }
  return { text: "no lockout", color: "muted" };
}

/** The line, as coloured parts; `null` is a daemon that did not answer. */
export function parts(status: Status | null, now: number): Part[] {
  if (!status) {
    return [{ text: "mimic off", color: "dim" }];
  }
  if (status.restoring) {
    return [{ text: "mimic starting…", color: "muted" }];
  }
  if (!status.proxyRunning) {
    return [{ text: "mimic stopped", color: "dim" }];
  }
  const usage = status.usage;
  if (!usage) {
    return [head(status), { text: "no usage yet", color: "muted" }];
  }

  const line: Part[] = [head(status)];
  const { pool, projection, pace } = usage;
  const used = Math.round(pool.usedPct);
  line.push({ text: `${pool.approx ? "≈" : ""}${100 - used}% left`, color: gauge(used) });
  if (pool.staleSince !== null) {
    line.push({ text: "usage data stale", color: "warning" });
    return line;
  }
  // Fresh reports but no rate claimed: too few readings yet.
  if (pace.short === null) {
    line.push({ text: "learning usage patterns", color: "wave" });
    return line;
  }
  // From the first rate on, early and firm figures read the same: the switch to a full history is silent.
  if (projection.usedPctAtReset !== null && projection.at !== null) {
    const ms = projection.at - now;
    line.push({
      text: `${100 - Math.round(projection.usedPctAtReset)}% in ${countdown(ms)}`,
      color: resetTint(ms),
    });
  }
  // The six-hour pace: the current regime, not the whole history.
  line.push(pacePart(pace.short, pace.sustainable));
  line.push(lockoutPart(usage, now));
  return line;
}
