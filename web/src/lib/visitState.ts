import {
  carryAskDrafts,
  clearDrafts,
  hasAskDrafts,
  restoreAskDrafts,
} from "@overlord/core/asks/drafts";
import { composerDrafts } from "@/features/chat/drafts";
import { tabStore } from "@/lib/storage";

/**
 * What the owner typed and has not sent (the chat composers' drafts and the asks' forms) lives for the visit: it dies
 * on signing out and rides a reload in the tab's store. Every such store is listed here, so none escapes either rule.
 */

// Both the upgrading page and the destination (including a rollback) use these keys.
const RELOADED_FOR = "overlord.reloaded-for";
const COMPOSER_CARRY = "overlord.composer-carry";
const ASK_CARRY = "overlord.ask-carry";

function readJson(raw: string | null): unknown {
  try {
    return raw === null ? null : JSON.parse(raw);
  } catch {
    return null;
  }
}

function clearCarry(): void {
  tabStore.write(ASK_CARRY, null);
  tabStore.write(COMPOSER_CARRY, null);
}

/** Forgets every draft, as signing out does. */
export function clearOnSignOut(): void {
  clearDrafts();
  composerDrafts.clearAll();
  clearCarry();
}

/** Whether a regular reload would lose any unsent compose or ask draft changes. */
export function hasUnkeptDraft(): boolean {
  return composerDrafts.unkept() || hasAskDrafts();
}

/** The tab's last reload target, even on a page that still landed on the stale build. */
export function lastReloadTarget(): string | null {
  return tabStore.read(RELOADED_FOR);
}

/** Stores the complete handoff before allowing the reload. A failed write leaves drafts on this page. */
export async function carryAcrossReload(build: string): Promise<boolean> {
  // A build identifier does not tell us whether the page we land on understands a carried base.
  const composer = await composerDrafts.carry("legacy");
  if (composer === null) {
    return false;
  }
  const asks = carryAskDrafts();
  if (
    tabStore.write(COMPOSER_CARRY, composer.length ? JSON.stringify(composer) : null) &&
    tabStore.write(ASK_CARRY, JSON.stringify(asks)) &&
    tabStore.write(RELOADED_FOR, build)
  ) {
    return true;
  }
  clearCarry();
  return false;
}

/** Takes back the drafts the page before carried, once, without allocating anything in the tab's store. */
export function restoreAfterReload(): void {
  const asks = readJson(tabStore.read(ASK_CARRY));
  const composer = tabStore.read(COMPOSER_CARRY);
  clearCarry();
  // A legacy writer always stored the ask array (even empty) before reloading. Without it, the composer snapshot
  // may come from an aborted reload, and the still-open page may since have sent or discarded that draft.
  if (Array.isArray(asks)) {
    composerDrafts.restoreCarried(readJson(composer));
    restoreAskDrafts(asks);
  }
}
