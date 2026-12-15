import { RECEIPT_MS, workOf } from "@overlord/core/notify/notify";
import { useEffect, useSyncExternalStore } from "react";
import { createListeners } from "@/lib/listeners";
import { useNotifications } from "@/lib/notify";
import { ProgressLine, Receipt, UndoBar } from "./WorkLines";

/**
 * Where the answers to the owner's own clicks show (the Undo bar, a receipt, work in flight): above the composer when
 * a chat is open (`WorkSlot`, which the composer places), else floating at the bottom centre of the window
 * (`FloatingWork`, from the notification layer). The slots mounted are counted here, so only one place draws them.
 */
let slots = 0;
const { notify: slotsChanged, subscribe: subscribeSlots } = createListeners();

function Lines() {
  const state = useNotifications();
  const { progress, receipt, undo } = workOf(state);
  if (progress.length === 0 && receipt === null && undo === null) {
    return null;
  }
  return (
    <div className="flex w-full flex-col gap-2">
      {progress.map((entry) => (
        <ProgressLine entry={entry} key={entry.id} />
      ))}
      {undo === null ? null : <UndoBar entry={undo} key={undo.id} />}
      {receipt === null ? null : <Receipt entry={receipt} key={receipt.id} ms={RECEIPT_MS} />}
    </div>
  );
}

/**
 * The work lines above the composer: in the flow, so they cover nothing; the floating place stands down meanwhile. Many
 * at once scroll inside a fifth of the window, so they never push the thread or the box off (DESIGN.md rule one).
 */
export function WorkSlot() {
  useEffect(() => {
    slots += 1;
    slotsChanged();
    return () => {
      slots -= 1;
      slotsChanged();
    };
  }, []);
  return (
    <div className="max-h-[20dvh] overflow-y-auto empty:hidden pb-2">
      <Lines />
    </div>
  );
}

/** The work lines where no composer is open: bottom centre, above the status strip and a phone's tab bar. */
export function FloatingWork() {
  const claimed = useSyncExternalStore(subscribeSlots, () => slots > 0);
  return claimed ? null : (
    <div className="pointer-events-none fixed inset-x-0 bottom-12 z-overlay flex justify-center px-3 max-md:bottom-[calc(4.5rem+env(safe-area-inset-bottom))]">
      <div className="pointer-events-auto flex w-[min(520px,100%)] justify-center">
        <Lines />
      </div>
    </div>
  );
}
