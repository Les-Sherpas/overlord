import { KINDS, kindLabel, type NavKind } from "@overlord/core/chat/navigator/entries";
import { cn } from "cn";
import {
  BotMessageSquareIcon,
  CircleCheckIcon,
  CircleQuestionMarkIcon,
  type LucideIcon,
  MessageCircleQuestionMarkIcon,
  SignpostIcon,
  TriangleAlertIcon,
  UserRoundIcon,
} from "lucide-react";
import { navigatorText } from "./navigator.i18n";

/** Each kind's icon (the cue that is not colour) and its colour, as text and as a fill. */
export const KIND_STYLE: Record<
  NavKind,
  { readonly icon: LucideIcon; readonly text: string; readonly fill: string; readonly css: string }
> = {
  ask: {
    css: "--nav-ask",
    fill: "bg-nav-ask",
    icon: CircleQuestionMarkIcon,
    // i18n-ignore: class name
    text: "text-nav-ask",
  },
  decision: {
    css: "--nav-decision",
    fill: "bg-nav-decision",
    icon: SignpostIcon,
    // i18n-ignore: class name
    text: "text-nav-decision",
  },
  // i18n-ignore: class name
  done: { css: "--nav-done", fill: "bg-nav-done", icon: CircleCheckIcon, text: "text-nav-done" },
  // i18n-ignore: class name
  user: { css: "--nav-user", fill: "bg-nav-user", icon: UserRoundIcon, text: "text-nav-user" },
  problem: {
    css: "--nav-problem",
    fill: "bg-nav-problem",
    icon: TriangleAlertIcon,
    // i18n-ignore: class name
    text: "text-nav-problem",
  },
  question: {
    css: "--nav-user",
    fill: "bg-nav-user",
    icon: MessageCircleQuestionMarkIcon,
    // i18n-ignore: class name
    text: "text-nav-user",
  },
  update: {
    css: "--nav-update",
    fill: "bg-nav-update",
    icon: BotMessageSquareIcon,
    // i18n-ignore: class name
    text: "text-muted-foreground",
  },
};

/** A kind's icon in its colour; hidden from a screen reader, which hears the kind in the line's label. */
export function KindIcon({
  kind,
  className,
}: {
  readonly kind: NavKind;
  readonly className?: string;
}) {
  const { icon: Icon, text } = KIND_STYLE[kind];
  return <Icon aria-hidden="true" className={cn("size-3.5 shrink-0", text, className)} />;
}

/**
 * The shape a moment's mark carries in the minimap's right lane, so kinds differ by more than their colour: an SVG path
 * in an 8×8 box, filled or stroked. The user's messages are the wide bars and updates the faint ones: they carry none.
 */
export const MARK_GLYPH: Partial<Record<NavKind, { readonly d: string; readonly ring: boolean }>> =
  {
    ask: { d: "M4 0.5A3.5 3.5 0 1 1 4 7.5A3.5 3.5 0 1 1 4 0.5Z", ring: false },
    decision: { d: "M4 0L8 4L4 8L0 4Z", ring: false },
    done: { d: "M1 1H7V7H1Z", ring: false },
    problem: { d: "M4 0.5L7.5 7.5H0.5Z", ring: false },
    question: { d: "M4 1A3 3 0 1 1 4 7A3 3 0 1 1 4 1Z", ring: true },
  };

/** A kind's minimap glyph in its colour, for the legend; nothing for a kind that has none. */
function MarkGlyph({ kind }: { readonly kind: NavKind }) {
  const glyph = MARK_GLYPH[kind];
  return (
    <svg
      aria-hidden="true"
      className={cn("size-2.5 shrink-0", KIND_STYLE[kind].text)}
      viewBox="0 0 8 8"
    >
      {glyph === undefined ? null : (
        <path
          d={glyph.d}
          // i18n-ignore: SVG paint
          fill={glyph.ring ? "none" : "currentColor"}
          // i18n-ignore: SVG paint
          stroke={glyph.ring ? "currentColor" : "none"}
          strokeWidth={glyph.ring ? 1.5 : 0}
        />
      )}
    </svg>
  );
}

/** What each colour, icon and minimap shape means: the kinds in order, each with its icon, colour, shape and name. */
export function Legend({ className }: { readonly className?: string }) {
  return (
    <ul
      aria-label={navigatorText("legend")}
      className={cn("flex flex-col gap-1.5 text-xs", className)}
    >
      {KINDS.map((kind) => (
        <li className="flex items-center gap-2" key={kind}>
          <KindIcon kind={kind} />
          <span className={cn("h-3 w-1 shrink-0 rounded-full", KIND_STYLE[kind].fill)} />
          <MarkGlyph kind={kind} />
          <span className="text-foreground">{kindLabel(kind)}</span>
        </li>
      ))}
    </ul>
  );
}
