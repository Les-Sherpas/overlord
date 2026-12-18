import type { ReactNode } from "react";
import { PAGE_MARGIN } from "@/components/organisms/PageHeader";
import { SidebarInset, SidebarProvider } from "@/components/organisms/Sidebar";
import { DockFrame } from "@/features/dock/Dock";

/**
 * The signed-in window's skeleton, which `Shell` fills with live parts and the stories with fixtures: fixed to what the
 * screen shows (`lib/visualViewport`), so with an iOS keyboard up the page ends right above it, composer and Send
 * included. Top to bottom: `banners` across the whole window, then the rail (`rail`) beside the page column (its
 * scroller `#page` holding `children`, then `pageFoot`) and the right dock, the phone's `tabBar` under them, then the
 * footer `strip`. Needs the dock's provider above it (`DockFrame`).
 */
export function ShellLayout({
  banners,
  rail,
  children,
  pageFoot,
  tabBar,
  strip,
}: {
  readonly banners?: ReactNode;
  readonly rail: ReactNode;
  readonly children: ReactNode;
  readonly pageFoot?: ReactNode;
  readonly tabBar?: ReactNode;
  readonly strip?: ReactNode;
}) {
  return (
    <SidebarProvider className="fixed inset-x-0 top-(--viewport-top) h-(--viewport-height) min-h-0 flex-col bg-card pt-[env(safe-area-inset-top)] pr-[env(safe-area-inset-right)] pl-[env(safe-area-inset-left)] md:pb-[env(safe-area-inset-bottom)]">
      <a
        className="sr-only z-chrome rounded-lg bg-card px-3 py-2 text-sm font-medium shadow-md focus:not-sr-only focus:fixed focus:top-2 focus:left-2"
        href="#page"
      >
        Skip to the page
      </a>
      {banners}
      {/* The rail's container is placed against this row, so it runs between the banners and the strip. */}
      <div className="relative flex min-h-0 w-full flex-1">
        {rail}
        {/* `overflow-clip`, not `hidden`: the shell's main area is never a scroller, not even for a focus or a
          scrollIntoView; only the page area under it and the pages' own panes scroll. */}
        <SidebarInset className="min-w-0 overflow-clip">
          {/* The page column (its scroller, then `pageFoot`) and the right dock beside it, header line to strip. */}
          <DockFrame>
            <div
              className="min-h-0 flex-1 overflow-y-auto outline-none"
              id="page"
              style={{ padding: PAGE_MARGIN }}
              tabIndex={-1}
            >
              {children}
            </div>
            {pageFoot}
          </DockFrame>
          {tabBar}
        </SidebarInset>
      </div>
      {strip}
    </SidebarProvider>
  );
}
