import { cn } from "cn";
import type { ReactNode } from "react";

const SIZE = { inherit: undefined, sm: "text-sm", xs: "text-xs" } as const;

/**
 * A failure said as one line of text, read out as it appears (`role="alert"`). Red by default; `muted` draws it in the
 * quiet text colour, for a failure its heading or form already marks. `size` `inherit` takes the text size of the block
 * around it.
 */
export function ErrorLine({
  size = "sm",
  muted = false,
  className,
  children,
}: {
  readonly size?: keyof typeof SIZE;
  readonly muted?: boolean;
  readonly className?: string;
  readonly children: ReactNode;
}) {
  return (
    <p
      className={cn(className, muted ? "text-muted-foreground" : "text-destructive", SIZE[size])}
      role="alert"
    >
      {children}
    </p>
  );
}
