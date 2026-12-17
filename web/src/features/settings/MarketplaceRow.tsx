/** One omp marketplace in Settings → Integrations → Marketplaces: its name, whether it is Overlord's own, its source, what it provides. */

import type { MarketplaceView } from "@overlord/api/plugins/query";
import type { ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import { marketplacesText } from "./Marketplaces.i18n";

/** `provides` is the marketplace's plugins, skills and MCP servers in words; `children` draws its controls under it. */
export function MarketplaceRow({
  marketplace,
  provides,
  children,
}: {
  readonly marketplace: MarketplaceView;
  readonly provides: string;
  readonly children?: ReactNode;
}) {
  return (
    <li className="flex flex-col gap-2 px-4 py-3.5 text-sm">
      <div className="flex min-w-0 flex-col gap-0.5">
        <span className="flex min-w-0 items-center gap-2 max-md:flex-wrap max-md:gap-y-1">
          <span className="truncate font-medium max-md:whitespace-normal max-md:wrap-anywhere">
            {marketplace.name}
          </span>
          {marketplace.overlord ? (
            <Badge variant="secondary">{marketplacesText("overlordPlugins")}</Badge>
          ) : null}
        </span>
        <span className="text-muted-foreground text-xs wrap-anywhere">{marketplace.source}</span>
        <span className="text-xs">{provides}</span>
      </div>
      {children}
    </li>
  );
}
