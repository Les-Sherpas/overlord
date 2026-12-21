import { cn } from "cn";
import { XIcon } from "lucide-react";
import type { ComponentType, ReactNode } from "react";
import { Button } from "@/components/atoms/Button";

const TONES = {
  warn: "border-warn-border bg-warn-soft text-warn",
  fault: "border-destructive-border bg-destructive-soft text-destructive",
} as const;

/**
 * A one-line strip across the top of the app about a state of the whole workspace: an `icon`, the bold `lead`, the
 * `detail` that follows it (read aloud on a phone, cut to the line at the desk: DESIGN.md rule one), an optional
 * `action`, and a dismiss button named `dismissLabel`.
 */
export function Banner({
  tone,
  icon: Icon,
  lead,
  detail,
  action,
  dismissLabel,
  onDismiss,
}: {
  readonly tone: keyof typeof TONES;
  readonly icon: ComponentType<{ className?: string; "aria-hidden"?: "true" }>;
  readonly lead: ReactNode;
  readonly detail: ReactNode;
  readonly action?: ReactNode;
  readonly dismissLabel: string;
  readonly onDismiss: () => void;
}) {
  return (
    <div
      className={cn("flex items-center gap-3 border-b px-4 py-1 text-sm", TONES[tone])}
      role="alert"
    >
      <Icon aria-hidden="true" className="size-4 shrink-0" />
      <p className="min-w-0 flex-1 truncate">
        <span className="font-semibold">{lead}</span>
        <span className="max-md:sr-only">{detail}</span>
      </p>
      {action}
      <Button
        aria-label={dismissLabel}
        className="shrink-0"
        onClick={onDismiss}
        size="dense"
        iconOnly
        title="Dismiss"
        variant="ghost"
      >
        <XIcon aria-hidden="true" />
      </Button>
    </div>
  );
}
