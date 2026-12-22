import { RECEIPT_MS, workOf } from "@overlord/core/notify/notify";
import { useId, useLayoutEffect, useSyncExternalStore } from "react";
import { HeldAnswerActions } from "@/features/readers/HeldAnswerActions";
import { createListeners } from "@/lib/listeners";
import { useNotifications } from "@/lib/notify";
import type { CountdownMemory } from "./useCountdown";
import { ProgressLine, Receipt, UndoBar } from "./WorkLines";

/**
 * Where the answers to the owner's own clicks show (the Undo bar, a receipt, work in flight): above the composer when
 * a chat is open (`WorkSlot`, which the composer places), else floating at the bottom centre of the window
 * (`FloatingWork`, from the notification layer). A modal can claim priority so its controls stay reachable.
 * Only the active host draws the lines; their clocks stay with the notification IDs when the host changes.
 */
const slots = new Set<string>();
const preferredSlots = new Set<string>();
const { notify: slotsChanged, subscribe: subscribeSlots } = createListeners();
const activeSlot = () =>
  preferredSlots.values().next().value ?? slots.values().next().value ?? null;
const undoClock: CountdownMemory = { current: null };
const receiptClock: CountdownMemory = { current: null };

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
      {undo === null ? null : <UndoBar entry={undo} key={undo.id} memory={undoClock} />}
      <HeldAnswerActions place="work" />
      {receipt === null ? null : (
        <Receipt entry={receipt} key={receipt.id} memory={receiptClock} ms={RECEIPT_MS} />
      )}
    </div>
  );
}

/**
 * The work lines above the composer: in the flow, so they cover nothing; the floating place stands down meanwhile. Many
 * at once scroll inside a fifth of the window, so they never push the thread or the box off (DESIGN.md rule one).
 */
export function WorkSlot({ preferred = false }: { readonly preferred?: boolean }) {
  const slot = useId();
  const active = useSyncExternalStore(subscribeSlots, activeSlot);
  useLayoutEffect(() => {
    const hosts = preferred ? preferredSlots : slots;
    hosts.add(slot);
    slotsChanged();
    return () => {
      hosts.delete(slot);
      slotsChanged();
    };
  }, [preferred, slot]);
  return (
    <div className="max-h-[20dvh] overflow-y-auto empty:hidden pb-2">
      {slot === active ? <Lines /> : null}
    </div>
  );
}

/** The work lines where no composer is open: bottom centre, above the status strip and a phone's tab bar. */
export function FloatingWork() {
  const active = useSyncExternalStore(subscribeSlots, activeSlot);
  return active !== null ? null : (
    <div className="pointer-events-none fixed inset-x-0 bottom-12 z-overlay flex justify-center px-3 max-md:bottom-[calc(4.5rem+env(safe-area-inset-bottom))]">
      <div className="pointer-events-auto flex w-[min(520px,100%)] justify-center">
        <Lines />
      </div>
    </div>
  );
}
