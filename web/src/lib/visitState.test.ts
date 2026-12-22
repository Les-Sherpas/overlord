import { clearDrafts, peekAskDraft, restoreAskDrafts } from "@overlord/core/asks/drafts";
import { toPending } from "@overlord/core/chat/cite";
import { draftKey } from "@overlord/core/chat/draft";
import { afterEach, expect, it, vi } from "vitest";
import { composerDrafts } from "@/features/chat/drafts";
import { tabStore } from "@/lib/storage";
import {
  carryAcrossReload,
  clearOnSignOut,
  hasUnkeptDraft,
  lastReloadTarget,
  restoreAfterReload,
} from "./visitState";

const ASK_CARRY_KEY = "overlord.ask-carry";
const CHAT = draftKey("test", "alpha");
const PART = {
  kind: "text",
  label: "Note",
  max: null,
  maxlength: null,
  min: null,
  minlength: null,
  name: "note",
  pattern: null,
  required: true,
  value: "still here",
} as const;
const ASK = { id: 1, parts: [PART], project: "test" };
const EXCERPT = toPending({ excerpt: "quoted", source: { at: null, author: "user", key: null } });
const DRAFT = { caret: 4, cited: [EXCERPT], files: [], images: [], refs: [], text: "kept" };

afterEach(() => {
  clearDrafts();
});

it("does not leave composer data for another reload when the tab refuses to keep the visit", async () => {
  composerDrafts.save(CHAT, DRAFT);
  restoreAskDrafts([ASK]);
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new DOMException("Storage full", "QuotaExceededError");
  });

  await expect(carryAcrossReload("new")).resolves.toBe(false);
  expect(lastReloadTarget()).toBeNull();
  expect(composerDrafts.load(CHAT)).toMatchObject({ cited: [EXCERPT] });
  expect(peekAskDraft("test", 1)).toEqual([PART]);

  composerDrafts.clearVisit();
  clearDrafts();
  restoreAfterReload();
  expect(composerDrafts.load(CHAT)).toMatchObject({ cited: [], text: "kept" });
  expect(peekAskDraft("test", 1)).toBeUndefined();
});

it("forgets the composers' drafts on signing out", () => {
  const clear = vi.spyOn(composerDrafts, "clearAll");
  clearOnSignOut();
  restoreAfterReload();

  expect(lastReloadTarget()).toBe("new");
  expect(composerDrafts.load(CHAT)).toBeNull();
  expect(peekAskDraft("test", 1)).toBeUndefined();
});
