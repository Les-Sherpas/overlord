import { cn } from "cn";
import type { ReactNode } from "react";

const SIZE = { inherit: undefined, sm: "text-sm", xs: "text-xs" } as const;

/**
 * A failure said as one line of text, read out as it appears (`role="alert"`). Red by default; `muted` draws it in the
 * quiet text colour, for a failure its heading or form already marks. `size` `inherit` takes the text size of the block
 * around it. `as="span"` sits it inside a sentence or a flex row; `id` lets a field point at it with `aria-describedby`.
 */
export function ErrorLine({
  as: Tag = "p",
  size = "sm",
  muted = false,
  id,
  className,
  children,
}: {
  readonly as?: "p" | "span";
  readonly size?: keyof typeof SIZE;
  readonly muted?: boolean;
  readonly id?: string;
  readonly className?: string;
  readonly children: ReactNode;
}) {
  return (
    <Tag
      className={cn(className, muted ? "text-muted-foreground" : "text-destructive", SIZE[size])}
      id={id}
      role="alert"
    >
      {children}
    </Tag>
  );
}
