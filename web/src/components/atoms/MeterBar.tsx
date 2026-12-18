import { cn } from "cn";

/**
 * A bar filled to `share` (0 to 1), drawn for the eye only: the caller says the figure in words or in a native
 * `<meter>`. It looks like `ProgressTrack`, without Base UI's progress root, whose hidden text would join the line's.
 */
export function MeterBar({
  share,
  className,
  fillClassName,
  ...props
}: {
  readonly share: number;
  /** The track's own classes: its width, height and background. */
  readonly className?: string;
  /** The fill's colour; the primary hue by default. */
  readonly fillClassName?: string;
} & Omit<React.ComponentProps<"span">, "children" | "className">) {
  return (
    <span
      {...props}
      aria-hidden="true"
      className={cn("block h-1 w-full overflow-hidden rounded-xs bg-muted", className)}
      data-slot="meter-bar"
    >
      <span
        className={cn("block h-full bg-primary", fillClassName)}
        style={{ width: `${Math.min(Math.max(share, 0), 1) * 100}%` }}
      />
    </span>
  );
}
