import { useSyncExternalStore } from "react";
import { createListeners } from "@/lib/listeners";

/**
 * Whether the page head's Questions list is open, and the ask it was opened at. The list is the one place an ask is
 * answered; every other place that names an ask (a pop-up, the notification centre, the home strip, the Tasks page, a
 * task's chip and menu) opens the list at it through `openQuestionsAt`, never a surface of its own.
 */
export type QuestionsMenuState = { readonly open: boolean; readonly ask: number | null };

const CLOSED: QuestionsMenuState = { ask: null, open: false };

let state: QuestionsMenuState = CLOSED;
const listeners = createListeners();

function set(next: QuestionsMenuState): void {
  state = next;
  listeners.notify();
}

/** Opens the Questions list at ask `id`: its row is scrolled into view and takes the focus. */
export function openQuestionsAt(id: number): void {
  set({ ask: id, open: true });
}

/** Opens or closes the list from its own button; opened this way it points at no ask. */
export function setQuestionsOpen(open: boolean): void {
  set(open ? { ask: null, open: true } : CLOSED);
}

/** The list's state now, for code outside React. */
export function getQuestionsMenu(): QuestionsMenuState {
  return state;
}

export function useQuestionsMenu(): QuestionsMenuState {
  return useSyncExternalStore(listeners.subscribe, getQuestionsMenu, getQuestionsMenu);
}
