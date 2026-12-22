import {
  carryAskDrafts,
  clearDrafts,
  hasAskDrafts,
  restoreAskDrafts,
} from "@overlord/core/asks/drafts";
import { z } from "zod";
import { composerDrafts } from "@/features/chat/drafts";
import { tabStore } from "@/lib/storage";

/**
 * What the owner typed and has not sent (the chat composers' drafts and the asks' forms) lives for the visit: it dies
 * on signing out and rides a reload in the tab's store. Every such store is listed here, so none escapes either rule.
 */

const RELOAD_KEY = "overlord.reload";
// The previous page can be running a released build that still writes these separate keys.
const LEGACY_RELOADED_FOR = "overlord.reloaded-for";
const LEGACY_COMPOSER_CARRY = "overlord.composer-carry";
const LEGACY_ASK_CARRY = "overlord.ask-carry";

const zReload = z.object({
  build: z.string(),
  carry: z.object({ asks: z.unknown(), composer: z.unknown() }).optional(),
});

function readJson(raw: string | null): unknown {
  try {
    return raw === null ? null : JSON.parse(raw);
  } catch {
    return null;
  }
}

function readReload(): z.infer<typeof zReload> | null {
  const result = zReload.safeParse(readJson(tabStore.read(RELOAD_KEY)));
  return result.success ? result.data : null;
}

function clearLegacyCarry(): void {
  tabStore.write(LEGACY_ASK_CARRY, null);
  tabStore.write(LEGACY_COMPOSER_CARRY, null);
}

/** Forgets every draft, as signing out does. */
export function clearOnSignOut(): void {
  clearDrafts();
  composerDrafts.clearAll();
  const reload = readReload();
  if (reload?.carry !== undefined) {
    tabStore.write(RELOAD_KEY, JSON.stringify({ build: reload.build }));
  }
  clearLegacyCarry();
}

/** Whether a regular reload would lose any unsent compose or ask draft changes. */
export function hasUnkeptDraft(): boolean {
  return composerDrafts.unkept() || hasAskDrafts();
}

/** The tab's last reload target, even on a page that still landed on the stale build. */
export function lastReloadTarget(): string | null {
  return readReload()?.build ?? tabStore.read(LEGACY_RELOADED_FOR);
}

/** Writes all draft carry and the loop guard in one operation; false leaves this page responsible for the drafts. */
export async function carryAcrossReload(build: string): Promise<boolean> {
  const composer = await composerDrafts.carry();
  if (composer === null) {
    return false;
  }
  const asks = carryAskDrafts();
  const carry = composer.length === 0 && asks.length === 0 ? undefined : { asks, composer };
  return tabStore.write(RELOAD_KEY, JSON.stringify({ build, carry }));
}

/** Takes back the drafts the page before carried, once. */
export function restoreAfterReload(): void {
  const reload = readReload();
  if (reload?.carry !== undefined) {
    clearLegacyCarry();
    if (tabStore.write(RELOAD_KEY, JSON.stringify({ build: reload.build }))) {
      composerDrafts.restoreCarried(reload.carry.composer);
      restoreAskDrafts(reload.carry.asks);
    }
    return;
  }

  // A rollback can write fresh legacy carry over an earlier build-only guard. The old page writes
  // the composer first, then asks (even when empty), then its reload target.
  const asks = tabStore.read(LEGACY_ASK_CARRY);
  const build = tabStore.read(LEGACY_RELOADED_FOR);
  if (asks === null || build === null) {
    clearLegacyCarry();
    return;
  }
  if (
    !tabStore.write(RELOAD_KEY, JSON.stringify({ build })) ||
    !tabStore.write(LEGACY_ASK_CARRY, null)
  ) {
    return;
  }
  const composer = tabStore.read(LEGACY_COMPOSER_CARRY);
  tabStore.write(LEGACY_COMPOSER_CARRY, null);
  composerDrafts.restoreCarried(readJson(composer));
  restoreAskDrafts(readJson(asks));
}
