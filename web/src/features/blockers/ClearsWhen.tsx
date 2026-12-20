import type { LucideIcon } from "lucide-react";
import { Tip } from "@/components/atoms/Tooltip";

/**
 * What ends a Blockers card or a host alert by itself, in words beside its icon: `clears when #687 lands`. A null
 * `label` is one nothing machine-checked ends, and `byHand` says so instead. One line cut with an ellipsis, its full text
 * in the title; with `wrap` the whole condition is shown at the surrounding text size and wraps, never cut (the Blockers
 * reader's box).
 */
export function ClearsWhen({
  icon: Icon,
  label,
  byHand = "clears only by hand",
  wrap = false,
}: {
  readonly icon: LucideIcon;
  readonly label: string | null;
  readonly byHand?: string;
  readonly wrap?: boolean;
}) {
  const text = label === null ? byHand : `clears when ${label}`;
  if (wrap) {
    return (
      <span className="inline-flex min-w-0 items-start gap-2" data-slot="clears-when">
        <Icon aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
        <span className="min-w-0 text-pretty break-words">
          {`${text.charAt(0).toUpperCase()}${text.slice(1)}`}
        </span>
      </span>
    );
  }
  return (
    <Tip text={`${text.charAt(0).toUpperCase()}${text.slice(1)}`}>
      <span
        className="inline-flex min-w-0 items-center gap-1 text-xs text-muted-foreground"
        data-slot="clears-when"
      >
        <Icon aria-hidden="true" className="size-3 shrink-0" />
        <span className="truncate">{text}</span>
      </span>
    </Tip>
  );
}
