/** One omp marketplace in Settings → Plugins: its name, whether it is Overlord's own, its source and its plugin count. */

import type { MarketplaceView } from "@overlord/api/plugins/query";
import type { ReactNode } from "react";
import { Badge } from "@/components/ui/badge";

/** `children` draws under the facts, the row's full width: a marketplace's own controls (its token). */
export function MarketplaceRow({
  marketplace,
  children,
}: {
  readonly marketplace: MarketplaceView;
  readonly children?: ReactNode;
}) {
  const count = marketplace.plugins.length;
  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3.5 text-sm">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex min-w-0 items-center gap-2 max-md:flex-wrap max-md:gap-y-1">
          <span className="truncate font-medium max-md:whitespace-normal max-md:wrap-anywhere">
            {marketplace.name}
          </span>
          {marketplace.overlord ? <Badge variant="secondary">Overlord's plugins</Badge> : null}
        </span>
        <span className="text-muted-foreground text-xs wrap-anywhere">{marketplace.source}</span>
      </div>
      <span className="shrink-0 text-muted-foreground text-xs tabular-nums">
        {count} {count === 1 ? "plugin" : "plugins"}
      </span>
      {children === undefined ? null : <div className="basis-full">{children}</div>}
    </li>
  );
}
