import { Popover } from "@base-ui/react/popover";
import { cn } from "cn";
import { type ReactNode, type Ref, useEffect, useRef } from "react";
import { HeaderIconButton, type HeaderTone } from "@/components/molecules/HeaderIconButton";
import { SHEET_BACKDROP, SHEET_POPUP, SHEET_POSITION } from "@/lib/phoneSheet";
import { useIsMobile } from "@/lib/useIsMobile";

/** The list's popup at the desk: elevation 2, its own scroll under a height cap. */
const DESK_POPUP =
  "z-overlay flex max-h-[min(32rem,var(--available-height))] w-96 max-w-[calc(100vw-2rem)] origin-(--transform-origin) flex-col overflow-y-auto rounded-lg bg-popover text-sm text-popover-foreground shadow-md ring-1 ring-foreground/10 outline-hidden duration-100 data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0";

/**
 * A page header's icon button that opens a list: a dropdown under it at the desk, a sheet from the bottom edge on a
 * phone. The list closes as `count` falls to zero, since nothing is left in it to act on. `hidden` draws nothing while
 * still watching the count, so a list left open then does not reopen with the next entry.
 */
export function HeaderMenuButton({
  icon,
  label,
  title,
  count,
  tone,
  open,
  onOpenChange,
  hidden = false,
  initialFocus,
  popupRef,
  children,
}: {
  readonly icon: ReactNode;
  /** The button's accessible name. */
  readonly label: string;
  /** The button's tooltip and the list's accessible name; on a phone its heading. */
  readonly title: string;
  readonly count: number;
  readonly tone?: HeaderTone | undefined;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly hidden?: boolean;
  /** The element the popup focuses first; `true` for its own default. */
  readonly initialFocus?: () => HTMLElement | boolean;
  readonly popupRef?: Ref<HTMLDivElement>;
  readonly children: ReactNode;
}) {
  const phone = useIsMobile();
  const had = useRef(0);
  useEffect(() => {
    if (open && had.current > 0 && count === 0) {
      onOpenChange(false);
    }
    had.current = count;
  }, [count, open, onOpenChange]);
  if (hidden) {
    return null;
  }
  return (
    <Popover.Root onOpenChange={onOpenChange} open={open}>
      <Popover.Trigger
        render={
          <HeaderIconButton count={count} icon={icon} label={label} tone={tone} tooltip={title} />
        }
      />
      <Popover.Portal>
        {phone ? <Popover.Backdrop className={SHEET_BACKDROP} /> : null}
        <Popover.Positioner
          className="isolate z-overlay outline-none"
          {...(phone ? SHEET_POSITION : { align: "end", side: "bottom", sideOffset: 4 })}
        >
          <Popover.Popup
            aria-label={title}
            className={cn(DESK_POPUP, phone && SHEET_POPUP, phone && "overflow-y-auto")}
            initialFocus={initialFocus}
            ref={popupRef}
          >
            {phone ? (
              <Popover.Title className="px-3 pt-2 pb-1 text-sm font-semibold">
                {title}
              </Popover.Title>
            ) : null}
            {children}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
