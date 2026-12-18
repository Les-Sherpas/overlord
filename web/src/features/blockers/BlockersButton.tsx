import { Popover } from "@base-ui/react/popover";
import { snapshotQuery } from "@overlord/api/snapshot";
import { blockersLabel, worstTone } from "@overlord/core/blockers/blockers";
import { useBlockers } from "@overlord/core/blockers/useBlockers";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { useQuery } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { cn } from "cn";
import { OctagonAlertIcon } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { SHEET_BACKDROP, SHEET_POPUP, SHEET_POSITION } from "@/components/ui/phone-sheet";
import { useIsMobile } from "@/components/ui/use-mobile";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { BlockersList } from "./BlockersList";

/** The list's popup at the desk: as the Questions list's. */
const DESK_POPUP =
  "z-overlay flex max-h-[min(32rem,var(--available-height))] w-96 max-w-[calc(100vw-2rem)] origin-(--transform-origin) flex-col overflow-y-auto rounded-lg bg-popover text-sm text-popover-foreground shadow-md ring-1 ring-foreground/10 outline-hidden duration-100 data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0";

/** The button's triplet by the worst open tone. */
const TONE = {
  danger:
    "border-destructive-border bg-destructive-soft text-destructive hover:border-destructive-border hover:bg-destructive-border/50 hover:text-destructive aria-expanded:bg-destructive-border/50 aria-expanded:text-destructive",
  info: "border-info-border bg-info-soft text-info hover:border-info-border hover:bg-info-border/50 hover:text-info aria-expanded:bg-info-border/50 aria-expanded:text-info",
  warn: "border-warn-border bg-warn-soft text-warn hover:border-warn-border hover:bg-warn-border/50 hover:text-warn aria-expanded:bg-warn-border/50 aria-expanded:text-warn",
} as const;

/**
 * The page head's Blockers button, drawn by `PageHeader` beside Questions: what holds the workspace's tasks (a task
 * waiting on another, a wait, a park, a refusing rule, a broken agent or infrastructure). The count is drawn in the worst
 * open tone, red then amber then blue; with none open nothing is drawn. It opens the list the entries are cleared from,
 * a dropdown under it, a sheet from the bottom edge on a phone.
 */
export function BlockersButton() {
  const dock = useDockOrNull();
  return dock === null ? null : <BlockersMenu project={dock.project} />;
}

function BlockersMenu({ project }: { readonly project: string }) {
  const router = useRouter();
  const phone = useIsMobile();
  const now = useNowEvery(AGE_STEP_MS);
  const blockers = useBlockers(project);
  const panel = useQuery(snapshotQuery(project)).data;
  const [open, setOpen] = useState(false);
  const had = useRef(0);
  const count = blockers?.length ?? 0;
  // The list closes as the last entry ends: nothing is left in it to act on.
  useEffect(() => {
    if (open && had.current > 0 && count === 0) {
      setOpen(false);
    }
    had.current = count;
  }, [count, open]);
  if (blockers === null || panel === undefined || count === 0) {
    return null;
  }
  const tone = worstTone(blockers) ?? "info";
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
              aria-label={blockersLabel(count)}
              className={cn("shrink-0", TONE[tone])}
              data-tone={tone}
              size="header"
              title="Blockers"
              variant="outline"
            />
          }
        >
          <OctagonAlertIcon aria-hidden="true" />
          <Count value={count} />
        </Popover.Trigger>
        <Popover.Portal>
          {phone ? <Popover.Backdrop className={SHEET_BACKDROP} /> : null}
          <Popover.Positioner
            className="isolate z-overlay outline-none"
            {...(phone ? SHEET_POSITION : { align: "end", side: "bottom", sideOffset: 4 })}
          >
            <Popover.Popup
              aria-label="Blockers"
              className={cn(DESK_POPUP, phone && SHEET_POPUP, phone && "overflow-y-auto")}
            >
              {phone ? (
                <Popover.Title className="px-3 pt-2 pb-1 text-sm font-semibold">
                  Blockers
                </Popover.Title>
              ) : null}
              <BlockersList
                blockers={blockers}
                main={panel.table.workspace.main ?? null}
                now={now}
                project={project}
              />
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
    </WorkspacePage>
  );
}
