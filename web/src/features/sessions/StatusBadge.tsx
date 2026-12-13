import type { Vocab } from "@overlord/api/vocab";
import { type BadgeStatus, statusWord } from "@overlord/core/sessions/status";
import { cn } from "cn";
import {
  CheckIcon,
  CircleDashedIcon,
  CircleIcon,
  type LucideIcon,
  MoonIcon,
  OctagonXIcon,
  TriangleAlertIcon,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";

type Look = {
  readonly tone: "destructive" | "warn" | "ok" | "secondary" | "outline";
  readonly icon: LucideIcon | null;
};

const LOOKS: Readonly<Record<BadgeStatus, Look>> = {
  between: { icon: CircleDashedIcon, tone: "secondary" },
  done: { icon: CheckIcon, tone: "outline" },
  idle: { icon: MoonIcon, tone: "secondary" },
  open: { icon: CircleIcon, tone: "outline" },
  stalled: { icon: TriangleAlertIcon, tone: "warn" },
  stopped: { icon: OctagonXIcon, tone: "destructive" },
  working: { icon: null, tone: "ok" },
};

/** The runtime fact behind an owner's word, said on hover only. */
const RUNTIME: Partial<Record<BadgeStatus, string>> = {
  between: "between turns: still assigned, no turn running now",
};

/**
 * A status as a badge, its tone and icon readable at a glance and its word on it (on a phone only in a table's narrow
 * column; `wordy` keeps it there too): a pulsing dot while the session is in a turn (still for a reader who asked for
 * less motion). `narrow` drops the word under 375px as well, the icon kept with the word for a screen reader: a chat's
 * header has no room for it there, and from 375px its title still reads. `explained`: a tap opens the badge's reason elsewhere, so it carries no tooltip.
 */
export function StatusBadge({
  status,
  wordy = false,
  narrow = false,
  explained = false,
  vocab,
}: {
  readonly status: BadgeStatus;
  readonly wordy?: boolean;
  readonly narrow?: boolean;
  readonly explained?: boolean;
  readonly vocab: Vocab;
}) {
  const look = LOOKS[status];
  const text = statusWord(status, vocab);
  const runtime = RUNTIME[status];
  const hide = narrow ? "max-[374px]:sr-only" : "max-sm:sr-only";
  return (
    <Badge
      className={cn(
        "h-6 gap-1.5 px-2.5 text-xs",
        narrow ? "max-[374px]:px-2" : !wordy && "max-sm:px-2",
      )}
      title={explained ? undefined : runtime === undefined ? text : `${text} · ${runtime}`}
      variant={look.tone}
    >
      {status === "working" ? (
        <span aria-hidden="true" className="relative inline-flex size-1.5">
          <span className="absolute inset-0 animate-ping rounded-full bg-ok-core opacity-70 motion-reduce:hidden" />
          <span className="relative size-1.5 rounded-full bg-ok-core" />
        </span>
      ) : null}
      {look.icon === null ? null : <look.icon aria-hidden="true" />}
      <span className={wordy ? undefined : hide}>{text}</span>
    </Badge>
  );
}
