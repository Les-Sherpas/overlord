/**
 * The app's one notification store and how a feature posts to it. Every feature says what happened and why
 * (`postNotice`, `postFailure`); the store's rules (`@overlord/core/notify/notify`) decide whether it pops up, shows a
 * receipt or an Undo bar, or waits in the centre. The centre's history lives in this tab's session storage, so a
 * reload keeps it and closing the tab forgets it; overlordd stores no notification.
 */

import {
  createNotifyStore,
  type Notice,
  type NoticeCause,
  type NotifyState,
} from "@overlord/core/notify/notify";
import { reasonParts } from "@overlord/core/notify/words";
import type { StringStore } from "@overlord/core/stringStore";
import { useSyncExternalStore } from "react";

/** This tab's session storage, read and written without throwing (private mode or a full store refuses). */
export const tabStore: StringStore = {
  read: (key) => {
    try {
      return window.sessionStorage.getItem(key);
    } catch {
      return null;
    }
  },
  write: (key, value) => {
    try {
      if (value === null) {
        window.sessionStorage.removeItem(key);
      } else {
        window.sessionStorage.setItem(key, value);
      }
      return true;
    } catch {
      return false;
    }
  },
};

export const notifications = createNotifyStore({
  now: () => Date.now(),
  store: tabStore,
  storageKey: "overlord-notifications",
});

/** A notice as a feature writes it: caused by the owner's own click unless it says otherwise. */
export type NoticeInput = Omit<Notice, "cause"> & { readonly cause?: NoticeCause };

/** Posts `input`; the id it returns turns it into its outcome (`notifications.update`) or takes it away. */
export function postNotice(input: NoticeInput): number {
  return notifications.notify({ cause: "you", ...input });
}

/**
 * Posts a failure titled `title` ("Couldn't sign out"): `reason`, when it reads as words, is the body; anything
 * technical (a status, several lines, a long text) goes behind Details instead.
 */
export function postFailure(
  title: string,
  reason: string,
  more: Omit<NoticeInput, "kind" | "title" | "body" | "details">,
): number {
  return postNotice({ ...more, ...reasonParts(reason), kind: "error", title });
}

/** The store's state, drawn again on each change. */
export function useNotifications(): NotifyState {
  return useSyncExternalStore(notifications.subscribe, notifications.snapshot);
}
