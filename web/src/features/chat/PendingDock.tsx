import { TriangleAlertIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { useIsMobile } from "@/components/ui/use-mobile";

/**
 * What waits on the owner over a chat's composer (questions, approvals, stalled sessions). At the desk it is drawn in
 * place. On a phone it is one 44px bar, "Needs you" and `line`, that opens the same content in a bottom sheet that
 * scrolls and never takes more than 80% of the screen, so the thread and the box keep the page. Nothing waiting: nothing
 * drawn; `children` are mounted only while the sheet is open.
 */
export function PendingDock({
  count,
  line,
  children,
}: {
  /** How many items wait; 0 draws nothing. */
  readonly count: number;
  /** The bar's one line: who waits and how. */
  readonly line: string;
  readonly children: ReactNode;
}) {
  const phone = useIsMobile();
  const [open, setOpen] = useState(false);
  if (!phone) {
    return <>{children}</>;
  }
  return (
    <>
      {count === 0 ? null : (
        <Button
          aria-haspopup="dialog"
          aria-label={`Needs you: ${line}. Open`}
          className="h-11 w-full justify-start gap-2 border-warn-border bg-warn-soft px-3 text-warn hover:bg-warn-soft"
          data-slot="pending-bar"
          onClick={() => setOpen(true)}
          variant="outline"
        >
          <TriangleAlertIcon aria-hidden="true" className="size-4 shrink-0" />
          <span className="min-w-0 flex-1 truncate text-left text-sm">
            <span className="font-semibold">Needs you</span> · {line}
          </span>
          <span className="shrink-0 rounded-sm border border-warn-border px-1.5 text-xs font-medium tabular-nums">
            {count}
          </span>
        </Button>
      )}
      <Sheet onOpenChange={setOpen} open={open && count > 0}>
        <SheetContent className="max-h-[80dvh] gap-2 pb-4" side="bottom">
          <SheetHeader>
            <SheetTitle>Needs you</SheetTitle>
            <SheetDescription>{line}</SheetDescription>
          </SheetHeader>
          <div
            className="flex min-h-0 flex-col gap-3 overflow-y-auto px-4 pb-2"
            data-slot="pending-list"
          >
            {children}
          </div>
        </SheetContent>
      </Sheet>
    </>
  );
}
