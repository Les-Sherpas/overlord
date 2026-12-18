import type { ReactNode } from "react";

/** The hint naming the chip under the pointer or caret, drawn over its mark at `at` in the box's frame. */
export function ChipTip({
  at,
  children,
  id,
}: {
  readonly at: { readonly left: number; readonly top: number };
  readonly children: ReactNode;
  readonly id: string;
}) {
  return (
    <div
      className="pointer-events-none absolute z-pane-popover w-max max-w-xs -translate-y-full rounded-md bg-foreground px-3 py-1.5 text-xs text-background shadow-md"
      id={id}
      role="tooltip"
      // The frame may be narrower than the tip: it never reaches past the composer's right edge.
      style={{
        left: at.left,
        top: at.top - 6,
        maxWidth: `max(4rem, calc(100% - ${Math.max(0, at.left)}px))`,
      }}
    >
      {children}
    </div>
  );
}
