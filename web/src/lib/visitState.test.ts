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

it("restores valid old ask drafts even when the previous composer carry is malformed", () => {
  tabStore.write("overlord.reloaded-for", "new");
  tabStore.write("overlord.composer-carry", "{not json");
  tabStore.write(
    ASK_CARRY_KEY,
    JSON.stringify([{ ...ASK, id: 2, parts: [{ kind: "choice" }] }, ASK]),
  );

  restoreAfterReload();

  expect(peekAskDraft("test", 1)).toEqual([PART]);
  expect(peekAskDraft("test", 2)).toBeUndefined();
});

it("does not revive a partial carry from an older page that stopped before committing the reload", async () => {
  await carryAcrossReload("earlier");
  tabStore.write("overlord.reloaded-for", "earlier");
  composerDrafts.save(CHAT, DRAFT);
  tabStore.write(
    "overlord.composer-carry",
    JSON.stringify([{ cited: [EXCERPT], images: [], key: CHAT }]),
  );
  composerDrafts.clearVisit();

  restoreAfterReload();

  expect(composerDrafts.load(CHAT)).toMatchObject({ cited: [], text: "kept" });
  expect(lastReloadTarget()).toBe("earlier");
  expect(tabStore.read("overlord.composer-carry")).toBeNull();
});

it("restores a completed rollback handoff once despite an earlier new-format guard", async () => {
  await carryAcrossReload("earlier");
  tabStore.write("overlord.reloaded-for", "rollback-target");
  composerDrafts.save(CHAT, DRAFT);
  tabStore.write(
    "overlord.composer-carry",
    JSON.stringify([{ cited: [EXCERPT], images: [], key: CHAT }]),
  );
  tabStore.write(ASK_CARRY_KEY, JSON.stringify([ASK]));
  composerDrafts.clearVisit();

  restoreAfterReload();

  expect(lastReloadTarget()).toBe("rollback-target");
  expect(composerDrafts.load(CHAT)).toMatchObject({ cited: [{ excerpt: "quoted" }] });
  expect(peekAskDraft("test", 1)).toEqual([PART]);

  composerDrafts.clearVisit();
  clearDrafts();
  tabStore.write("overlord.reloaded-for", null);
  restoreAfterReload();

  expect(lastReloadTarget()).toBe("rollback-target");
  expect(composerDrafts.load(CHAT)).toMatchObject({ cited: [], text: "kept" });
  expect(peekAskDraft("test", 1)).toBeUndefined();
});

it("retains a completed rollback handoff when writing its new guard is refused", async () => {
  await carryAcrossReload("earlier");
  tabStore.write("overlord.reloaded-for", "rollback-target");
  tabStore.write(ASK_CARRY_KEY, JSON.stringify([ASK]));
  const reject = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new DOMException("Storage full", "QuotaExceededError");
  });

  restoreAfterReload();
  expect(lastReloadTarget()).toBe("earlier");
  expect(peekAskDraft("test", 1)).toBeUndefined();

  reject.mockRestore();
  restoreAfterReload();
  expect(lastReloadTarget()).toBe("rollback-target");
  expect(peekAskDraft("test", 1)).toEqual([PART]);
});

it("carries both stores together, restores them once, and remembers the target after consumption", async () => {
  restoreAskDrafts([ASK]);
  expect(hasUnkeptDraft()).toBe(true);
  composerDrafts.save(CHAT, DRAFT);

  await expect(carryAcrossReload("new")).resolves.toBe(true);
  composerDrafts.clearVisit();
  clearDrafts();
  restoreAfterReload();

  expect(lastReloadTarget()).toBe("new");
  expect(composerDrafts.load(CHAT)).toMatchObject({ cited: [{ excerpt: "quoted" }] });
  expect(peekAskDraft("test", 1)).toEqual([PART]);

  composerDrafts.clearVisit();
  clearDrafts();
  restoreAfterReload();
  expect(hasUnkeptDraft()).toBe(false);
  expect(composerDrafts.load(CHAT)).toMatchObject({ cited: [], text: "kept" });
  expect(peekAskDraft("test", 1)).toBeUndefined();
});

it.each(["{not json", JSON.stringify([{ id: 1, parts: null, project: "test" }])])(
  "drops malformed ask carry without blocking the next page: %s",
  (raw) => {
    tabStore.write("overlord.reloaded-for", "new");
    tabStore.write(ASK_CARRY_KEY, raw);

    restoreAfterReload();

    expect(peekAskDraft("test", 1)).toBeUndefined();
    expect(tabStore.read(ASK_CARRY_KEY)).toBeNull();
  },
);

it("signing out forgets both current drafts and any waiting to be restored", async () => {
  restoreAskDrafts([ASK]);
  composerDrafts.save(CHAT, DRAFT);
  await carryAcrossReload("new");

  clearOnSignOut();
  restoreAfterReload();

  expect(lastReloadTarget()).toBe("new");
  expect(composerDrafts.load(CHAT)).toBeNull();
  expect(peekAskDraft("test", 1)).toBeUndefined();
});
