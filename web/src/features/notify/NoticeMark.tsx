import type { NoticeKind } from "@overlord/core/notify/notify";
import { cn } from "cn";

/** What a mark can show: a notice's kind, or `needs` for what waits on the owner (the centre's open asks). */
export type MarkKind = NoticeKind | "needs";

/** A mark's text tone: the AA token, never its `-core` decoration. */
export const KIND_TONE: Readonly<Record<MarkKind, string>> = {
  error: "text-destructive",
  info: "text-info",
  loading: "text-primary",
  needs: "text-purple",
  success: "text-ok",
  warning: "text-warn",
};

/** A kind's border, where the kind is weighty enough to draw one (the pop-up). */
export const KIND_BORDER: Readonly<Record<NoticeKind, string>> = {
  error: "border-destructive-border",
  info: "border-info-border",
  loading: "border-accent-border",
  success: "border-ok-border",
  warning: "border-warn-border",
};

const GLYPH = {
  fill: "none",
  stroke: "var(--card)",
  strokeLinecap: "round",
  strokeWidth: 2.2,
} as const;
const LINE = {
  fill: "none",
  stroke: "currentColor",
  strokeLinecap: "round",
  strokeWidth: 2,
} as const;

/**
 * A kind's mark, one distinct shape each so the kind reads without its colour (WCAG 1.4.1): a disc with a check
 * (success), a ring with an "i" (info), a triangle (warning), an octagon with an × (error), a rounded square with a "?"
 * (needs you) and an open arc that turns (work in flight; it pulses for a reader who asked for less motion).
 */
export function NoticeMark({
  kind,
  className,
}: {
  readonly kind: MarkKind;
  readonly className?: string;
}) {
  return (
    <svg
      aria-hidden="true"
      className={cn("size-5 shrink-0", KIND_TONE[kind], className)}
      data-kind={kind}
      viewBox="0 0 24 24"
    >
      {kind === "success" ? (
        <>
          <circle cx="12" cy="12" fill="currentColor" r="10" />
          <path d="m7.5 12.5 3 3 6-7" {...GLYPH} />
        </>
      ) : null}
      {kind === "info" ? (
        <>
          <circle cx="12" cy="12" r="9.2" {...LINE} />
          <path d="M12 11v5" {...LINE} />
          <circle cx="12" cy="7.8" fill="currentColor" r="1.25" />
        </>
      ) : null}
      {kind === "warning" ? (
        <>
          <path
            d="M12 3.2 21.3 19.6H2.7z"
            fill="currentColor"
            stroke="currentColor"
            strokeLinejoin="round"
            strokeWidth="2.4"
          />
          <path d="M12 9.5v4.2" {...GLYPH} />
          <circle cx="12" cy="16.6" fill="var(--card)" r="1.15" />
        </>
      ) : null}
      {kind === "error" ? (
        <>
          <path d="M8.2 2.5h7.6l5.7 5.7v7.6l-5.7 5.7H8.2l-5.7-5.7V8.2z" fill="currentColor" />
          <path d="m8.8 8.8 6.4 6.4M15.2 8.8l-6.4 6.4" {...GLYPH} />
        </>
      ) : null}
      {kind === "needs" ? (
        <>
          <rect fill="currentColor" height="19" rx="5.5" width="19" x="2.5" y="2.5" />
          <path d="M9.4 9.4a2.7 2.7 0 0 1 5.2.9c0 1.8-2.6 2.4-2.6 2.4" {...GLYPH} />
          <circle cx="12" cy="16.6" fill="var(--card)" r="1.1" />
        </>
      ) : null}
      {kind === "loading" ? (
        <g className="origin-center animate-spin motion-reduce:animate-pulse">
          <circle cx="12" cy="12" opacity="0.25" r="9" {...LINE} />
          <path d="M21 12a9 9 0 0 0-9-9" {...LINE} />
        </g>
      ) : null}
    </svg>
  );
}
