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

it.each(["overlord.composer-carry", ASK_CARRY_KEY, "overlord.reloaded-for"])(
  "does not leave partial carry when storing %s fails",
  async (refused) => {
    composerDrafts.save(CHAT, DRAFT);
    restoreAskDrafts([ASK]);
    const setItem = Storage.prototype.setItem;
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (
      this: Storage,
      key,
      value,
    ) {
      if (key === refused) {
        throw new DOMException("Storage full", "QuotaExceededError");
      }
      setItem.call(this, key, value);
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
  },
);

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

it("does not revive a partial carry from an older page that stopped before committing the reload", () => {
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

it("restores a completed rollback handoff once", () => {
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
  restoreAfterReload();

  expect(lastReloadTarget()).toBe("rollback-target");
  expect(composerDrafts.load(CHAT)).toMatchObject({ cited: [], text: "kept" });
  expect(peekAskDraft("test", 1)).toBeUndefined();
});

it("restores a completed rollback handoff even if the tab cannot allocate more storage", () => {
  tabStore.write("overlord.reloaded-for", "rollback-target");
  tabStore.write(ASK_CARRY_KEY, JSON.stringify([ASK]));
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new DOMException("Storage full", "QuotaExceededError");
  });

  restoreAfterReload();

  expect(lastReloadTarget()).toBe("rollback-target");
  expect(peekAskDraft("test", 1)).toEqual([PART]);
  expect(tabStore.read(ASK_CARRY_KEY)).toBeNull();
});

it("writes a handoff that the rollback page can return to both draft stores", async () => {
  restoreAskDrafts([ASK]);
  composerDrafts.save(CHAT, DRAFT);

  await expect(carryAcrossReload("older-build")).resolves.toBe(true);
  composerDrafts.clearVisit();
  clearDrafts();

  // The released reader reads the two draft keys independently; it does not know this module.
  composerDrafts.restoreCarried(JSON.parse(tabStore.read("overlord.composer-carry") ?? "null"));
  restoreAskDrafts(JSON.parse(tabStore.read(ASK_CARRY_KEY) ?? "null"));
  expect(tabStore.read("overlord.reloaded-for")).toBe("older-build");
  expect(composerDrafts.load(CHAT)).toMatchObject({ cited: [{ excerpt: "quoted" }] });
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
