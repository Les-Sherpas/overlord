import { Progress as ProgressPrimitive } from "@base-ui/react/progress";
import { clamp01, marginOf, progressText } from "@overlord/core/sessions/progress";
import { cn } from "cn";
import { InfoIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import {
  Popover,
  PopoverContent,
  PopoverDescription,
  PopoverTitle,
  PopoverTrigger,
} from "@/components/atoms/Popover";
import { ProgressIndicator, ProgressTrack } from "@/components/atoms/ProgressTrack";

/**
 * A fraction of the work done with the watcher's confidence baked in as its margin of error: solid up to the low end of
 * the plausible range, lighter from there to the progress, a marker at the progress, faint on to the high end. A low
 * confidence widens the band. Its accessible name and value text carry both numbers; the percentage beside it is for
 * the eye. The marker at the progress reads on both the fill and the band.
 */
export function ProgressBar({
  progress,
  confidence,
  tone = "ok",
  className,
  rootClassName,
  trackClassName,
}: {
  readonly progress: number;
  readonly confidence: number;
  /** `warn` for a watcher behind or failing; `held` for a last state nothing updates, grey. */
  readonly tone?: "ok" | "warn" | "held";
  /** The track's own classes: its width and height. */
  readonly className?: string;
  /** The root's own classes, for a bar that spans its container. */
  readonly rootClassName?: string;
  /**
   * Classes on the track itself, after the default fill: a row's meter frames it with `border-border`, so the
   * unfilled part of the bar is visible against the card (contrast, not decoration).
   */
  readonly trackClassName?: string;
}) {
  const percent = Math.round(clamp01(progress) * 100);
  const margin = marginOf(confidence);
  const low = Math.max(0, percent - margin);
  const high = Math.min(100, percent + margin);
  const text = progressText(progress, confidence);
  return (
    <ProgressPrimitive.Root
      aria-label={`Progress ${percent}%, confidence ${Math.round(clamp01(confidence) * 100)}%`}
      className={cn(
        "inline-flex min-w-0 items-center gap-1.5",
        tone === "held" && "text-muted-foreground",
        rootClassName,
      )}
      getAriaValueText={() => text}
      value={percent}
    >
      <ProgressTrack className={cn("h-1.5 w-12 shrink-0", className, trackClassName)}>
        <span
          className={cn("absolute inset-y-0", BAND[tone])}
          data-slot="progress-band"
          style={{ left: `${low}%`, width: `${high - low}%` }}
        />
        <ProgressIndicator className={cn("relative transition-none", FILL[tone])} />
        <span
          className="absolute inset-y-0 bg-card/35"
          style={{ left: `${low}%`, width: `${percent - low}%` }}
        />
        {percent === 0 ? null : (
          <span
            className="absolute inset-y-0 w-0.5 -translate-x-full bg-foreground/70"
            style={{ left: `${percent}%` }}
          />
        )}
      </ProgressTrack>
      <span aria-hidden="true" className="tabular-nums">
        {percent}%
      </span>
    </ProgressPrimitive.Root>
  );
}

const FILL = { held: "bg-muted-foreground", ok: "bg-ok-core", warn: "bg-warn-core" } as const;
const BAND = {
  held: "bg-muted-foreground/40",
  ok: "bg-ok-core/50",
  warn: "bg-warn-core/50",
} as const;

/**
 * The info icon beside a progress bar: why the watcher is as sure as it is. A popover rather than a hover tooltip, so a
 * focused icon opens on Enter or Space and a tap opens it too; hovering opens it as well.
 */
export function ConfidenceInfo({
  progress,
  confidence,
  reason,
}: {
  readonly progress: number;
  readonly confidence: number;
  readonly reason: string;
}) {
  return (
    <Popover>
      <PopoverTrigger
        openOnHover={true}
        render={
          <Button
            aria-label="Why this confidence"
            className="border-transparent bg-transparent text-subtle-foreground pointer-coarse:size-11"
            size="inline"
            iconOnly
            variant="ghost"
          />
        }
      >
        <InfoIcon aria-hidden="true" />
      </PopoverTrigger>
      <PopoverContent align="start" className="w-64 gap-1 text-xs">
        <PopoverTitle className="text-xs">{progressText(progress, confidence)}</PopoverTitle>
        <span className="text-muted-foreground">
          The lighter part of the bar is the plausible range: the lower the confidence, the wider it
          is.
        </span>
        {reason.trim() === "" ? null : (
          <PopoverDescription className="text-xs [overflow-wrap:anywhere]">
            {reason}
          </PopoverDescription>
        )}
      </PopoverContent>
    </Popover>
  );
}
