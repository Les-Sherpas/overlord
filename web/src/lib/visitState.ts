import { carryAskDrafts, clearDrafts, restoreAskDrafts } from "@overlord/core/asks/drafts";
import { composerDrafts } from "@/features/chat/drafts";
import { tabStore } from "@/lib/storage";

/**
 * What the owner typed and has not sent (the chat composers' drafts and the asks' forms) lives for the visit: it dies
 * on signing out and rides a reload in the tab's store. Every such store is listed here, so none escapes either rule.
 */

/** Forgets every draft, as signing out does. */
export function clearOnSignOut(): void {
  clearDrafts();
  composerDrafts.clearAll();
}

/** Whether a draft holds something the owner cannot type again (an image, a cite): the reason to hold a reload. */
export function hasUnkeptDraft(): boolean {
  return composerDrafts.unkept();
}

/** Writes every draft into the tab's store for `restoreAfterReload`; false when the store refused them. */
export async function carryAcrossReload(): Promise<boolean> {
  return (await composerDrafts.carry(tabStore)) && carryAskDrafts(tabStore);
}

/** Takes back the drafts the page before carried, once. */
export function restoreAfterReload(): void {
  composerDrafts.restoreCarried(tabStore);
  restoreAskDrafts(tabStore);
}
