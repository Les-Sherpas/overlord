import { Dialog as DialogPrimitive } from "@base-ui/react/dialog";
import { cn } from "cn";
import { Maximize2Icon, XIcon } from "lucide-react";
import {
  type ComponentProps,
  type ReactNode,
  type RefObject,
  useEffect,
  useId,
  useRef,
} from "react";
import { Button } from "@/components/atoms/Button";

/** The `history.state` key the full-screen view's own entry carries, so the browser's back closes the view. */
const BACK_KEY = "overlordLensFullscreen";

/**
 * While `open`, one history entry of the same URL stands for the view: the browser's back (a button, a swipe, Alt+←)
 * pops it and `close` runs; a close by any other way (Esc, the close button) takes the entry back off. The entry copies
 * the router's state, so the router reads the same location on the pop.
 */
function useBackCloses(open: boolean, close: () => void): void {
  const marker = useId();
  const closer = useRef(close);
  closer.current = close;
  useEffect(() => {
    if (!open) {
      return;
    }
    const ours = () =>
      (window.history.state as Record<string, unknown> | null)?.[BACK_KEY] === marker;
    window.history.pushState(
      { ...(window.history.state as object | null), [BACK_KEY]: marker },
      "",
    );
    const popped = () => {
      if (!ours()) {
        closer.current();
      }
    };
    window.addEventListener("popstate", popped);
    return () => {
      window.removeEventListener("popstate", popped);
      if (ours()) {
        window.history.back();
      }
    };
  }, [open, marker]);
}

/** The button beside a lens's title that opens it full screen; `LensFullscreen`'s `finalFocus` is its ref. */
export function LensFullscreenButton({
  title,
  className,
  ...props
}: { readonly title: string } & Omit<ComponentProps<typeof Button>, "title" | "children">) {
  return (
    <Button
      aria-label={`Open ${title} full screen`}
      className={cn("shrink-0 text-muted-foreground", className)}
      size="inline"
      iconOnly
      title="Full screen"
      variant="ghost"
      {...props}
    >
      <Maximize2Icon />
    </Button>
  );
}

/**
 * A lens full screen: a modal over the whole viewport (phones included, `h-dvh` and the safe areas) on the chat's
 * reading theme, its title and a close button on a bar, `children` (the lens's frame on the `fullscreen` host) in a body
 * that scrolls; the frame's unused wheel turns scroll it (`LensBody`'s passthrough). Esc, the close button and the
 * browser's back close it, and focus returns to `finalFocus` (the button that opens it; the frame took it when a click
 * on the lens opened it). An Esc pressed inside the frame never reaches the page: the frame's host passes it on
 * (`LensBody`'s `onEscape`) and its owner closes the view.
 */
export function LensFullscreen({
  open,
  onOpenChange,
  title,
  finalFocus,
  children,
}: {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly title: string;
  readonly finalFocus: RefObject<HTMLElement | null>;
  readonly children: ReactNode;
}) {
  useBackCloses(open, () => onOpenChange(false));
  return (
    <DialogPrimitive.Root onOpenChange={(next) => onOpenChange(next)} open={open}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Popup
          className="reading fixed inset-0 z-overlay flex h-dvh w-dvw flex-col bg-reading text-foreground outline-none duration-100 data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0"
          data-lens-fullscreen=""
          finalFocus={finalFocus}
        >
          <div className="flex items-center gap-2 border-b bg-card px-3 py-2 pt-[max(0.5rem,env(safe-area-inset-top))] pr-[max(0.75rem,env(safe-area-inset-right))] pl-[max(0.75rem,env(safe-area-inset-left))] text-card-foreground">
            <DialogPrimitive.Title className="min-w-0 flex-1 truncate font-medium text-sm">
              {title}
            </DialogPrimitive.Title>
            <DialogPrimitive.Close
              aria-label="Close full screen"
              render={<Button size="control" iconOnly title="Close (Esc)" variant="ghost" />}
            >
              <XIcon />
            </DialogPrimitive.Close>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 pt-4 pb-[max(1rem,env(safe-area-inset-bottom))] sm:px-6">
            {children}
          </div>
        </DialogPrimitive.Popup>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}
