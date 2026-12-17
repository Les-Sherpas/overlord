/**
 * Mimic's status line, its pure half: vendored from acme/mimic
 * (`mimic-status.ts` under `crates/proxyd/assets`) at 7cf55d7 (`Status`, `LastFallback`, `Part`, `Tint`, `BLUE`, `gauge`,
 * `resetTint`, `countdown`, `fallbackInUse`, `head`, `parts`), so the usage bar says what Mimic's own line says, word for
 * word. Changed only where this tree's lint asks (no non-null assertion, braces, formatting); change Mimic first, then copy
 * the change here.
 */
import { locale } from "../i18n/language";
import { usageCoreText } from "./usageCore.i18n";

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

/** A request that left the pool, as `/status`'s `fallbackStatus.lastFallback` names it. */
export type LastFallback = { reasonLabel: string; provider?: string | null | undefined };

/** The fields of proxyd's `/status` this line reads. */
export type Status = {
  proxyRunning: boolean;
  restoring?: boolean | undefined;
  poolLocked?: boolean | undefined;
  fallbackReady?: boolean | undefined;
  fallbackStatus?:
    | {
        poolLocked?: boolean | undefined;
        /** Every account is blocked. */
        allBlocked?: boolean | undefined;
        /** Why accounts are blocked; `short` is the head's word for each. */
        reasons: { code: string; label: string; short: string }[];
        /** The latest request when it fell back, else the latest that did. */
        lastFallback?: LastFallback | null | undefined;
      }
    | null
    | undefined;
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
    return usageCoreText("countdownUnderMinute");
  }
  if (minutes < 60) {
    return usageCoreText("countdownMinutes", { minutes });
  }
  const hours = Math.floor(minutes / 60);
  if (hours < 24) {
    return usageCoreText("countdownHours", { hours, minutes: minutes % 60 });
  }
  return usageCoreText("countdownDays", { days: Math.floor(hours / 24), hours: hours % 24 });
}

/** The fallback provider serving requests now, or null. Locked: the last one that served, while a provider is up.
 * Open: the latest request's, which `lastFallback` is only while no seat is blocked. */
function fallbackInUse(
  status: Status,
  locked: boolean,
): { provider: string; reasonLabel: string } | null {
  const diagnostics = status.fallbackStatus;
  const last = diagnostics?.lastFallback;
  if (!diagnostics || !last?.provider) {
    return null;
  }
  const serving = locked ? status.fallbackReady : !diagnostics.allBlocked;
  return serving ? { provider: last.provider, reasonLabel: last.reasonLabel } : null;
}

/** The head's words: `fallback: <provider>` while one serves, `all seats blocked, fallback available` while one could,
 * `incompatible` while none can. */
function head(status: Status): Part {
  const tags = (words: string[]): string => {
    const unique = [...new Set(words)];
    return unique.length > 0 ? ` (${unique.join(", ")})` : "";
  };
  const locked = Boolean(status.poolLocked || status.fallbackStatus?.poolLocked);
  const why = locked
    ? tags((status.fallbackStatus?.reasons ?? []).map((reason) => reason.short))
    : "";
  const serving = fallbackInUse(status, locked);
  if (serving) {
    const reasons = locked ? why : tags([serving.reasonLabel]);
    return {
      text: usageCoreText("fallback", { provider: serving.provider, reasons }),
      color: "warning",
    };
  }
  if (locked) {
    return status.fallbackReady
      ? { text: usageCoreText("allSeatsBlocked", { why }), color: "warning" }
      : { text: usageCoreText("incompatible", { why }), color: "error" };
  }
  // i18n-ignore: Mimic's own name
  return { text: "mimic", color: "success" };
}

/** The pace, against the sustainable one when the short pace is over it. */
function pacePart(short: number, sustainable: number | null): Part {
  const tenths = new Intl.NumberFormat(locale(), {
    maximumFractionDigits: 1,
    minimumFractionDigits: 1,
    useGrouping: false,
  });
  return sustainable !== null && sustainable > 0 && short > sustainable
    ? {
        text: usageCoreText("paceOver", {
          pace: tenths.format(short),
          sustainable: tenths.format(sustainable),
        }),
        color: "warning",
      }
    : { text: usageCoreText("pace", { pace: tenths.format(short) }), color: "muted" };
}

type Usage = NonNullable<Status["usage"]>;

/** A ready model names a lockout from 15% risk and replaces realm's; without it, realm's lockout stands. */
function lockoutPart(usage: Usage, now: number): Part {
  const { lockout, prediction } = usage;
  const ready = prediction?.state === "ready" ? prediction : null;
  const risk = ready?.pLockout ?? 0;
  const lockoutText = (at: number, length: string): string =>
    length === ""
      ? usageCoreText("lockoutIn", { countdown: countdown(at - now) })
      : usageCoreText("lockoutInFor", { countdown: countdown(at - now), length });
  if (ready) {
    if (risk >= RISK_FLOOR && ready.atP50 !== null) {
      const length = ready.forHoursP50 === null ? "" : countdown(ready.forHoursP50 * HOUR_MS);
      return {
        text: usageCoreText("lockoutRisk", {
          lockout: lockoutText(ready.atP50, length),
          risk: Math.round(risk * 100),
        }),
        color: "warning",
      };
    }
    return { text: usageCoreText("noLockout"), color: "muted" };
  }
  if (lockout) {
    const length = lockout.back === null ? "" : countdown(lockout.back - lockout.at);
    return { text: lockoutText(lockout.at, length), color: "warning" };
  }
  return { text: usageCoreText("noLockout"), color: "muted" };
}

/** The line, as coloured parts; `null` is a daemon that did not answer. */
export function parts(status: Status | null, now: number): Part[] {
  if (!status) {
    return [{ text: usageCoreText("mimicOff"), color: "dim" }];
  }
  if (status.restoring) {
    return [{ text: usageCoreText("mimicStarting"), color: "muted" }];
  }
  if (!status.proxyRunning) {
    return [{ text: usageCoreText("mimicStopped"), color: "dim" }];
  }
  const usage = status.usage;
  if (!usage) {
    return [head(status), { text: usageCoreText("noUsage"), color: "muted" }];
  }

  const line: Part[] = [head(status)];
  const { pool, projection, pace } = usage;
  const used = Math.round(pool.usedPct);
  line.push({
    text: usageCoreText(pool.approx ? "leftApprox" : "left", { pct: 100 - used }),
    color: gauge(used),
  });
  if (pool.staleSince !== null) {
    line.push({ text: usageCoreText("stale"), color: "warning" });
    return line;
  }
  // Fresh reports but no rate claimed: too few readings yet.
  if (pace.short === null) {
    line.push({ text: usageCoreText("learning"), color: "wave" });
    return line;
  }
  // From the first rate on, early and firm figures read the same: the switch to a full history is silent.
  if (projection.usedPctAtReset !== null && projection.at !== null) {
    const ms = projection.at - now;
    line.push({
      text: usageCoreText("leftIn", {
        countdown: countdown(ms),
        pct: 100 - Math.round(projection.usedPctAtReset),
      }),
      color: resetTint(ms),
    });
  }
  // The six-hour pace: the current regime, not the whole history.
  line.push(pacePart(pace.short, pace.sustainable));
  line.push(lockoutPart(usage, now));
  return line;
}
