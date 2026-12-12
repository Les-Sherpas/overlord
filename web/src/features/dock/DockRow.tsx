import type { ReactNode } from "react";

/**
 * A tab's second row, drawn by the tab's own body as its first child: about 36px (48px on a phone, so a 44px button keeps a margin) under the dock's strip, 16px inset,
 * the tab's facts on the left and its actions on the right. On a phone the facts wrap onto more lines rather than be
 * cut, the row growing with them. The dock owns the height, inset, surface and rule, so every tab's row is the same
 * row; the tab owns what it says.
 */
export function DockRow({
  facts,
  actions,
}: {
  readonly facts: ReactNode;
  readonly actions?: ReactNode;
}) {
  return (
    <div
      className="@container/row flex h-9 shrink-0 items-center gap-2 border-b border-border-faint bg-sidebar px-4 text-xs text-muted-foreground max-md:h-auto max-md:min-h-12 max-md:py-1"
      data-slot="dock-row"
    >
      <div className="flex min-w-0 flex-1 items-center gap-2 max-md:flex-wrap max-md:gap-y-0.5">
        {facts}
      </div>
      {actions === null || actions === undefined ? null : (
        <div className="flex shrink-0 items-center gap-1">{actions}</div>
      )}
    </div>
  );
}
