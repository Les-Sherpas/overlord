import { Popover } from "@base-ui/react/popover";
import { snapshotQuery } from "@overlord/api/snapshot";
import { useMessagePins, usePinMessage } from "@overlord/core/chat/useMessagePins";
import type { PanelLink } from "@overlord/core/panel/context";
import { useQuery } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { cn } from "cn";
import { PinIcon } from "lucide-react";
import type { ReactNode } from "react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { SHEET_BACKDROP, SHEET_POPUP, SHEET_POSITION } from "@/components/ui/phone-sheet";
import { useIsMobile } from "@/components/ui/use-mobile";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { MessagePinRow } from "./MessagePinRow";

/** The list's popup at the desk: as the Blockers list's. */
const DESK_POPUP =
  "z-overlay flex max-h-[min(32rem,var(--available-height))] w-96 max-w-[calc(100vw-2rem)] origin-(--transform-origin) flex-col overflow-y-auto rounded-lg bg-popover text-sm text-popover-foreground shadow-md ring-1 ring-foreground/10 outline-hidden duration-100 data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0";

/**
 * The page head's Pins button: the messages the user pinned in this workspace, newest first. Drawn only while there is
 * one; it opens a dropdown under the button, a sheet from the bottom edge on a phone. `renderLens` draws a pin that
 * carried a lens under its row; without it the pin shows its text alone.
 */
export function MessagePinsButton({
  renderLens,
}: {
  readonly renderLens?: ((lensId: string) => ReactNode) | undefined;
}) {
  const dock = useDockOrNull();
  return dock === null ? null : <MessagePinsMenu project={dock.project} renderLens={renderLens} />;
}

function MessagePinsMenu({
  project,
  renderLens,
}: {
  readonly project: string;
  readonly renderLens?: ((lensId: string) => ReactNode) | undefined;
}) {
  const router = useRouter();
  const phone = useIsMobile();
  const pins = useMessagePins(project);
  const { unpin } = usePinMessage(project);
  const panel = useQuery(snapshotQuery(project)).data;
  const [open, setOpen] = useState(false);
  const had = useRef(0);
  const count = pins?.length ?? 0;
  // The list closes as the last pin goes: nothing is left in it to act on.
  useEffect(() => {
    if (open && had.current > 0 && count === 0) {
      setOpen(false);
    }
    had.current = count;
  }, [count, open]);
  if (pins === null || panel === undefined || count === 0) {
    return null;
  }
  return (
    <WorkspacePage
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      vocab={panel.vocab}
    >
      <Popover.Root onOpenChange={setOpen} open={open}>
        <Popover.Trigger
          render={
            <Button
              aria-label={count === 1 ? "1 pin" : `${count} pins`}
              className="shrink-0"
              size="header"
              title="Pins"
              variant="outline"
            />
          }
        >
          <PinIcon aria-hidden="true" />
          <Count value={count} />
        </Popover.Trigger>
        <Popover.Portal>
          {phone ? <Popover.Backdrop className={SHEET_BACKDROP} /> : null}
          <Popover.Positioner
            className="isolate z-overlay outline-none"
            {...(phone ? SHEET_POSITION : { align: "end", side: "bottom", sideOffset: 4 })}
          >
            <Popover.Popup
              aria-label="Pins"
              className={cn(DESK_POPUP, phone && SHEET_POPUP, phone && "overflow-y-auto")}
            >
              {phone ? (
                <Popover.Title className="px-3 pt-2 pb-1 text-sm font-semibold">Pins</Popover.Title>
              ) : null}
              <ul className="flex min-w-0 flex-col">
                {pins.map((pin) => (
                  <MessagePinRow
                    key={pin.id}
                    onUnpin={unpin}
                    pin={pin}
                    project={project}
                    renderLens={renderLens}
                  />
                ))}
              </ul>
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
    </WorkspacePage>
  );
}
