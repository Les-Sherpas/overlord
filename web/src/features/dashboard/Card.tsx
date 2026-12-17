import type { DashboardCard } from "@overlord/core/dashboard/cards";
import { cn } from "cn";
import { GripVerticalIcon } from "lucide-react";
import type { ReactNode } from "react";
import { ROW_FOCUS } from "@/components/panel/Section";
import { CiteItem } from "./CiteItem";
import { dashboardText } from "./dashboard.i18n";
import { useChrome } from "./gridChrome";

/** A card's `%` handle: what typing `%` in the composer finds it by. */
function Handle({ value }: { readonly value: string }) {
  return (
    <span className="hidden max-w-24 shrink truncate rounded-sm border border-border px-1 font-mono text-muted-foreground text-xs @[20rem]:inline">
      %{value}
    </span>
  );
}

/**
 * A card: its head (grip, title, `%` handle, Cite and the head's own actions), then its body, which scrolls inside the
 * card when it does not fit. `flush` lets the body reach the card's edges (a plugin frame draws its own padding).
 */
export function Card({
  card,
  title,
  actions,
  flush = false,
  children,
}: {
  readonly card: DashboardCard;
  readonly title: ReactNode;
  readonly actions?: ReactNode;
  readonly flush?: boolean;
  readonly children: ReactNode;
}) {
  const chrome = useChrome();
  return (
    <section
      aria-label={card.item.title}
      className={cn(
        "@container relative flex h-full min-h-0 min-w-0 flex-col overflow-hidden rounded-xl border border-border bg-card",
        chrome?.dragging && "border-ring ring-2 ring-ring",
      )}
    >
      <div
        className={cn(
          "flex min-w-0 shrink-0 flex-wrap items-center gap-x-2 gap-y-1 p-3",
          flush ? "pb-2" : "pb-0",
          chrome !== null && "cursor-grab touch-none select-none active:cursor-grabbing",
        )}
        onPointerCancel={chrome?.onPointerEnd}
        onPointerDown={chrome?.onHeadPointerDown}
        onPointerMove={chrome?.onPointerMove}
        onPointerUp={chrome?.onPointerEnd}
      >
        {chrome === null ? null : (
          <button
            aria-label={dashboardText("grip", {
              col: chrome.cell.col + 1,
              h: chrome.cell.h,
              row: chrome.cell.row + 1,
              title: card.item.title,
              w: chrome.cell.w,
            })}
            className={cn(
              ROW_FOCUS,
              "-ml-1 inline-flex shrink-0 cursor-grab items-center text-subtle-foreground hover:text-foreground pointer-coarse:min-h-11",
            )}
            data-grip=""
            onKeyDown={chrome.onGripKeyDown}
            type="button"
          >
            <GripVerticalIcon aria-hidden="true" className="size-4" />
          </button>
        )}
        <h2 className="min-w-24 flex-1 truncate font-semibold text-foreground text-sm">{title}</h2>
        <Handle value={card.item.ref} />
        {actions}
        <CiteItem item={card.item} />
      </div>
      <div
        className={cn(
          "flex min-h-0 flex-1 flex-col overflow-y-auto overscroll-contain",
          flush ? "border-border-faint border-t" : "gap-3 p-3 pt-3",
        )}
      >
        {children}
      </div>
      {chrome === null ? null : (
        <span
          aria-hidden="true"
          className="absolute right-0 bottom-0 flex size-4 cursor-se-resize touch-none items-end justify-end p-1 pointer-coarse:size-8"
          onPointerCancel={chrome.onPointerEnd}
          onPointerDown={chrome.onResizePointerDown}
          onPointerMove={chrome.onPointerMove}
          onPointerUp={chrome.onPointerEnd}
        >
          <span className="size-2 rounded-br-sm border-border-strong border-r-2 border-b-2" />
        </span>
      )}
    </section>
  );
}
