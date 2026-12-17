import {
  type Part,
  parts,
  type Rgb,
  type Status,
  type Tint,
} from "@overlord/core/usage/mimic-status";
import { usageCoreText } from "@overlord/core/usage/usageCore.i18n";
import type { CSSProperties } from "react";
import { clamp } from "@/lib/clamp";

/**
 * A theme colour or an animation, on the panel's palette; an RGB part is drawn by `PartView`. `dim` reads as muted:
 * the subtle tone falls to 4.49:1 on the light page.
 */
const CLASS: Record<Exclude<Tint, Rgb>, string> = {
  dim: "text-muted-foreground",
  error: "text-destructive",
  muted: "text-muted-foreground",
  rainbow: "text-info animate-pulse",
  success: "text-ok",
  // i18n-ignore: a class list
  text: "text-foreground",
  warning: "text-warn",
  wave: "text-muted-foreground animate-pulse",
};

/** The share left a part says (`66% left`, `≈66% left` while approximate), or null for any other part. */
function shareLeft(text: string): number | null {
  const pct = /\d+/u.exec(text)?.[0];
  return pct !== undefined &&
    (text === usageCoreText("left", { pct }) || text === usageCoreText("leftApprox", { pct }))
    ? Number(pct)
    : null;
}

/**
 * The share-left colour on the panel's status tokens: ok while at most half the week is spent, easing to warn at three
 * quarters and to destructive with it spent. Nothing turns amber while the budget is calm, and no step jumps a colour.
 * Mimic's own hue (`gauge`) reads under 3:1 on a light page at green and yellow; these tokens pass in both themes, and
 * so does every mix between two of them.
 */
export function gaugeTone(usedPct: number): CSSProperties {
  const used = clamp(usedPct, 0, 100);
  let color = "var(--ok)";
  if (used > 75) {
    color = `color-mix(in oklab, var(--destructive) ${(used - 75) * 4}%, var(--warn))`;
  } else if (used > 50) {
    color = `color-mix(in oklab, var(--warn) ${(used - 50) * 4}%, var(--ok))`;
  }
  return { color };
}

/**
 * One part: its words kept together, the state in its tone (no dot: overlordd's cell in the footer strip carries the
 * one health dot), the share left with the gauge it reads as. The only other RGB part, the projection within the hour
 * before the reset (Mimic's `BLUE`), draws in the info tone, with no gauge.
 */
function PartView({ part, index }: { readonly part: Part; readonly index: number }) {
  if (typeof part.color === "object") {
    const left = shareLeft(part.text);
    if (left === null) {
      return <span className="font-semibold text-info">{part.text}</span>;
    }
    return (
      <span
        className="inline-flex items-center gap-1.5 font-semibold"
        style={gaugeTone(100 - left)}
      >
        <span
          aria-hidden="true"
          className="inline-block h-1.5 w-16 overflow-hidden rounded-[1px] bg-foreground/10 max-md:w-8"
          data-testid="usage-gauge"
        >
          <span className="block h-full bg-current" style={{ width: `${left}%` }} />
        </span>
        {part.text}
      </span>
    );
  }
  if (index === 0) {
    return <span className={`font-semibold ${CLASS[part.color]}`}>{part.text}</span>;
  }
  return <span className={CLASS[part.color]}>{part.text}</span>;
}

/**
 * Whether a part keeps its place on a phone's one line: the state, the share left, and anything in a warning or error
 * tone (a lockout, stale figures). The rest (the projection, the pace) is in the details.
 */
function kept(part: Part, index: number): boolean {
  return (
    index === 0 ||
    part.color === "warning" ||
    part.color === "error" ||
    (typeof part.color === "object" && shareLeft(part.text) !== null)
  );
}

/**
 * Mimic's status line, drawn on the web: the same parts, in the same words and order. In the strip it is one line: a
 * phone keeps the parts that matter at a glance (`kept`), and whatever still does not fit ends in an ellipsis. `whole`
 * (the details panel) draws every part, wrapping between parts, so nothing the strip cut is lost.
 */
export function UsageLine({
  status,
  now,
  whole = false,
}: {
  readonly status: Status | null;
  readonly now: number;
  readonly whole?: boolean;
}) {
  const line = parts(status, now);
  if (whole) {
    // Wrapped, a separator would open the next line: parts sit apart by their gap instead.
    return (
      <span className="flex flex-wrap items-center gap-x-3 gap-y-0.5 tabular-nums">
        {line.map((part, i) => (
          <span className="whitespace-nowrap" key={part.text}>
            <PartView index={i} part={part} />
          </span>
        ))}
      </span>
    );
  }
  return (
    <span className="block truncate tabular-nums" data-testid="usage-line">
      {line.map((part, i) => (
        <span className={kept(part, i) ? undefined : "max-md:hidden"} key={part.text}>
          {/* The separator leads its part, so a part a phone leaves out takes its own with it. */}
          {i === 0 ? null : (
            <span aria-hidden="true" className="px-1.5 text-subtle-foreground/60">
              ·
            </span>
          )}
          <PartView index={i} part={part} />
        </span>
      ))}
    </span>
  );
}
