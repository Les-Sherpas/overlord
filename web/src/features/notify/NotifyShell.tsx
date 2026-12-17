import type { AskJson } from "@overlord/api/client/types.gen";
import { askSummary } from "@overlord/core/asks/parseForm";
import { useNeeds } from "@overlord/core/home/useNeeds";
import { askKey } from "@overlord/core/notify/centre";
import { firstSentence } from "@overlord/core/notify/words";
import { useEffect, useEffectEvent, useRef } from "react";
import { useDock } from "@/features/dock/DockProvider";
import { notifications } from "@/lib/notify";
import { toggleCentre } from "./Bell";
import { notifyUiText } from "./notify.i18n";
import { useApprovalOutcomes } from "./useApprovalOutcomes";

/**
 * A session's question as it arrives pops up as a decision: who asks and what; Answer opens the centre, whose Needs
 * you lists it as the home does. The asks open when the page loads only count on the bell; an ask answered anywhere
 * takes its pop-up away.
 */
function useAsksPopUp(asks: readonly AskJson[] | null, openCentre: () => void): void {
  const known = useRef<ReadonlySet<number> | null>(null);
  const ids = asks?.map((ask) => ask.id).join(",") ?? null;
  const arrived = useEffectEvent((now: readonly AskJson[]) => {
    const was = known.current;
    known.current = new Set(now.map((ask) => ask.id));
    if (was === null) {
      return;
    }
    for (const ask of now) {
      if (!was.has(ask.id)) {
        notifications.notify({
          ...firstSentence(askSummary(ask.html)),
          action: { label: notifyUiText("answer"), run: openCentre },
          area: notifyUiText("ask"),
          cause: "agent",
          key: askKey(ask.id),
          kind: "decision",
          session: ask.session,
        });
      }
    }
    for (const id of was) {
      if (!known.current.has(id)) {
        notifications.removeByKey(askKey(id));
      }
    }
  });
  // biome-ignore lint/correctness/useExhaustiveDependencies: the ids are what changed; the effect event reads the asks.
  useEffect(() => {
    if (asks !== null) {
      arrived(asks);
    }
  }, [ids]);
}

/**
 * The notifications' part of the shell, inside the dock: the store hears whether the centre is on screen (nothing
 * pops up over it), `Alt+N` opens and closes it, and new asks pop up.
 */
export function NotifyShell({ project }: { readonly project: string }) {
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
  const read = useNeeds(project);
  useAsksPopUp(read?.needs.asks ?? null, () => latest.current.openNotifications());
  return null;
}
