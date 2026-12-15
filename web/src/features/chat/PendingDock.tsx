import { cn } from "cn";
import { ChevronUpIcon, TriangleAlertIcon } from "lucide-react";
import { type ReactNode, useId, useRef, useState } from "react";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { useIsMobile } from "@/components/ui/use-mobile";

/**
 * What waits on the owner over a chat's composer (questions, approvals, stalled sessions), held to DESIGN.md's rule one:
 * it never takes the chat's room by itself. At every size it is one 44px bar, "Needs you" and `line` with the count,
 * and its items show only once the owner opens it: on a phone in a bottom sheet (at most 80% of the screen, scrolling),
 * at the desk in a region under the bar capped at 40% of the window, scrolling, that gives way before the thread does. One tap (the bar again, the sheet's
 * close, Escape, the backdrop) gives the whole chat back. An item that opens a dialog (an ask's form) folds the bar's
 * surface first, so closing that dialog is the one tap back to the whole chat. The items stay mounted, hidden, while
 * folded: the dialog an item opened lives in it. Nothing waiting draws nothing.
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
  const regionId = useId();
  const list = useRef<HTMLDivElement>(null);
  if (count === 0) {
    return null;
  }
  const shown = open && !phone;
  // A tap in the list that opened a dialog of its own (not the sheet holding the list) folds the surface under it.
  const foldUnderDialog = () =>
    requestAnimationFrame(() => {
      const dialogs = document.querySelectorAll('[role="dialog"], [role="alertdialog"]');
      if ([...dialogs].some((d) => !d.contains(list.current))) {
        setOpen(false);
      }
    });
  const items = (
    <div
      className={cn("flex min-h-0 flex-col gap-3 overflow-y-auto", phone ? "px-4 pb-2" : "flex-1")}
      data-slot="pending-list"
      onClickCapture={foldUnderDialog}
      ref={list}
    >
      {children}
    </div>
  );
  return (
    <>
      <button
        aria-controls={phone ? undefined : regionId}
        aria-expanded={phone ? undefined : shown}
        aria-haspopup={phone ? "dialog" : undefined}
        aria-label={`Needs you: ${line}. ${shown ? "Hide" : "Show"}`}
        className="flex h-11 w-full shrink-0 items-center gap-2 rounded-md border border-warn-border bg-warn-soft px-3 text-warn outline-none hover:bg-warn/10 focus-visible:ring-3 focus-visible:ring-ring/50"
        data-slot="pending-bar"
        onClick={() => setOpen(!open)}
        type="button"
      >
        <TriangleAlertIcon aria-hidden="true" className="size-4 shrink-0" />
        <span className="min-w-0 flex-1 truncate text-left text-sm">
          <span className="font-semibold">Needs you</span> · {line}
        </span>
        <span className="shrink-0 rounded-sm border border-warn-border px-1.5 text-xs font-medium tabular-nums">
          {count}
        </span>
        {phone ? null : (
          <ChevronUpIcon
            aria-hidden="true"
            className={cn("size-4 shrink-0 transition-transform", shown && "rotate-180")}
          />
        )}
      </button>
      {phone ? (
        <Sheet onOpenChange={setOpen} open={open}>
          <SheetContent className="max-h-[80dvh] gap-2 pb-4" keepMounted side="bottom">
            <SheetHeader>
              <SheetTitle>Needs you</SheetTitle>
              <SheetDescription>{line}</SheetDescription>
            </SheetHeader>
            {items}
          </SheetContent>
        </Sheet>
      ) : (
        <section
          aria-label="What needs you"
          className="flex max-h-[40dvh] min-h-0 flex-col"
          hidden={!shown}
          id={regionId}
        >
          {items}
        </section>
      )}
    </>
  );
}
