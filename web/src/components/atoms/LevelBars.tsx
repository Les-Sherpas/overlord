import { cn } from "cn";

/**
 * A level drawn as rising bars, the first `filled` of `count` drawn full and the rest faint, in the text colour. It is
 * decorative: the caller says the level in words beside it or to a screen reader.
 */
export function LevelBars({
  filled,
  count = 3,
  className,
  ...props
}: Omit<React.ComponentProps<"svg">, "children"> & {
  readonly filled: number;
  readonly count?: 3 | 4;
}) {
  const step = 10 / count;
  return (
    <svg
      aria-hidden="true"
      className={cn("size-3 shrink-0", className)}
      data-slot="level-bars"
      viewBox="0 0 12 12"
      {...props}
    >
      {Array.from({ length: count }, (_, i) => {
        const height = 3 + (i * 8) / (count - 1);
        return (
          <rect
            fill="currentColor"
            height={height}
            // biome-ignore lint/suspicious/noArrayIndexKey: the bars are fixed positions, never reordered.
            key={i}
            opacity={i < filled ? 1 : 0.25}
            rx={0.6}
            width={step * 0.65}
            x={1 + i * step}
            y={11 - height}
          />
        );
      })}
    </svg>
  );
}
