import { useEffect, useRef } from "react";
import { useDock } from "@/features/dock/DockProvider";
import { notifications } from "@/lib/notify";
import { toggleCentre } from "./Bell";
import { useApprovalOutcomes } from "./useApprovalOutcomes";

/**
 * The notifications' part of the shell, inside the dock: the store hears whether the centre is on screen (nothing
 * pops up over it), `Alt+N` opens and closes it, and approvals' outcomes are posted. A session's question never pops
 * up: the Questions dock, the header's counters and the centre already show it.
 */
export function NotifyShell() {
  const dock = useDock();
  const open = dock.visible && dock.active === "notifications";
  useEffect(() => {
    notifications.setCentreOpen(open);
    return () => notifications.setCentreOpen(false);
  }, [open]);
  const latest = useRef(dock);
  latest.current = dock;
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.code === "KeyN" &&
        event.altKey &&
        !event.metaKey &&
        !event.ctrlKey &&
        latest.current.enabled
      ) {
        // Always: Option+N is a dead key on a Mac and would type a tilde into the box.
        event.preventDefault();
        toggleCentre(latest.current);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
  useApprovalOutcomes();
  return null;
}
