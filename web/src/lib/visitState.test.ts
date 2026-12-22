import { clearDrafts, peekAskDraft, restoreAskDrafts } from "@overlord/core/asks/drafts";
import { toPending } from "@overlord/core/chat/cite";
import { draftKey, parseDraft } from "@overlord/core/chat/draft";
import { afterEach, expect, it, vi } from "vitest";
import { z } from "zod";
import { composerDrafts } from "@/features/chat/drafts";
import { browserStore, tabStore } from "@/lib/storage";
import {
  carryAcrossReload,
  clearOnSignOut,
  hasUnkeptDraft,
  lastReloadTarget,
  restoreAfterReload,
} from "./visitState";

const ASK_CARRY_KEY = "overlord.ask-carry";
const COMPOSER_CARRY_KEY = "overlord.composer-carry";
const RELOADED_FOR_KEY = "overlord.reloaded-for";
const CHAT = draftKey("test", "alpha");
const CHAT_STORAGE_KEY = `overlord.composer-draft:${CHAT}`;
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

// The composer reader at 584d00e2 accepts this shape, strips unknown fields (including `base`),
// and gets its text, caret, chips and files from local storage, not from the handoff.
const rollbackCarry = z.array(
  z.object({
    cited: z.array(
      z.object({
        comment: z.string().optional(),
        excerpt: z.string(),
        queueKey: z.string().optional(),
        source: z.record(z.string(), z.unknown()),
      }),
    ),
    images: z.array(z.object({ data: z.string(), type: z.string() })),
    key: z.string(),
  }),
);

function loadAsRollback() {
  const raw: unknown = JSON.parse(tabStore.read(COMPOSER_CARRY_KEY) ?? "null");
  const parsed = rollbackCarry.safeParse(raw);
  const entry = parsed.success ? parsed.data.find(({ key }) => key === CHAT) : undefined;
  const base = parseDraft(browserStore.read(CHAT_STORAGE_KEY));
  return entry === undefined
    ? base
    : { caret: base?.caret ?? 0, cited: entry.cited, text: base?.text ?? "" };
}

afterEach(() => {
  clearDrafts();
});

it.each([COMPOSER_CARRY_KEY, ASK_CARRY_KEY, RELOADED_FOR_KEY])(
  "does not leave partial carry when storing %s fails",
  async (refused) => {
    composerDrafts.save(CHAT, DRAFT);
    restoreAskDrafts([ASK]);
    const setItem = Storage.prototype.setItem;
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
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
  tabStore.write(RELOADED_FOR_KEY, "new");
  tabStore.write(COMPOSER_CARRY_KEY, "{not json");
  tabStore.write(
    ASK_CARRY_KEY,
    JSON.stringify([{ ...ASK, id: 2, parts: [{ kind: "choice" }] }, ASK]),
  );

  restoreAfterReload();

  expect(peekAskDraft("test", 1)).toEqual([PART]);
  expect(peekAskDraft("test", 2)).toBeUndefined();
});

it.each([null, "{not json"])(
  "does not resurrect a discarded citation after an incomplete legacy handoff (ask key: %s)",
  (asks) => {
    tabStore.write(RELOADED_FOR_KEY, "earlier");
    composerDrafts.save(CHAT, DRAFT);
    tabStore.write(
      COMPOSER_CARRY_KEY,
      JSON.stringify([{ cited: [EXCERPT], images: [], key: CHAT }]),
    );
    tabStore.write(ASK_CARRY_KEY, asks);
    composerDrafts.clearAll(); // Clearing the draft does not touch the old tab snapshot.

    restoreAfterReload();

    expect(composerDrafts.load(CHAT)).toBeNull();
    expect(lastReloadTarget()).toBe("earlier");
    expect(tabStore.read(COMPOSER_CARRY_KEY)).toBeNull();
  },
);

it.each([true, false])(
  "restores a completed legacy handoff once when the marker was refused (ask draft: %s)",
  (hasAsk) => {
    composerDrafts.save(CHAT, DRAFT);
    const setItem = Storage.prototype.setItem;
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (key === RELOADED_FOR_KEY) {
        throw new DOMException("Storage full", "QuotaExceededError");
      }
      setItem.call(this, key, value);
    });

    // The old writer always wrote the composer, then the asks (even `[]`), and reloaded
    // without checking whether writing the target marker succeeded.
    expect(tabStore.write(COMPOSER_CARRY_KEY, JSON.stringify([{ ...DRAFT, key: CHAT }]))).toBe(
      true,
    );
    expect(tabStore.write(ASK_CARRY_KEY, JSON.stringify(hasAsk ? [ASK] : []))).toBe(true);
    expect(tabStore.write(RELOADED_FOR_KEY, "new")).toBe(false);
    composerDrafts.clearVisit();

    restoreAfterReload();

    expect(lastReloadTarget()).toBeNull();
    expect(composerDrafts.load(CHAT)).toMatchObject({
      cited: [{ excerpt: "quoted" }],
      text: "kept",
    });
    expect(peekAskDraft("test", 1)).toEqual(hasAsk ? [PART] : undefined);

    composerDrafts.clearVisit();
    clearDrafts();
    restoreAfterReload();

    expect(composerDrafts.load(CHAT)).toMatchObject({ cited: [], text: "kept" });
    expect(peekAskDraft("test", 1)).toBeUndefined();
  },
);

it("restores a completed rollback handoff even if the tab cannot allocate more storage", () => {
  tabStore.write(RELOADED_FOR_KEY, "rollback-target");
  tabStore.write(ASK_CARRY_KEY, JSON.stringify([ASK]));
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new DOMException("Storage full", "QuotaExceededError");
  });

  restoreAfterReload();

  expect(lastReloadTarget()).toBe("rollback-target");
  expect(peekAskDraft("test", 1)).toEqual([PART]);
  expect(tabStore.read(ASK_CARRY_KEY)).toBeNull();
});

it("waits for the newest composer base to become durable before handing off to an old reader", async () => {
  restoreAskDrafts([ASK]);
  composerDrafts.save(CHAT, { ...DRAFT, caret: 0, cited: [], text: "older text" });
  const setItem = Storage.prototype.setItem;
  const refuse = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (
    this: Storage,
    key,
    value,
  ) {
    if (this === window.localStorage && key === CHAT_STORAGE_KEY) {
      throw new DOMException("Storage full", "QuotaExceededError");
    }
    setItem.call(this, key, value);
  });
  composerDrafts.save(CHAT, DRAFT);

  await expect(carryAcrossReload("older-build")).resolves.toBe(false);
  expect(lastReloadTarget()).toBeNull();
  expect(composerDrafts.load(CHAT)).toEqual(DRAFT);
  expect(peekAskDraft("test", 1)).toEqual([PART]);
  expect(loadAsRollback()).toMatchObject({ text: "older text" });

  refuse.mockRestore();
  await expect(carryAcrossReload("older-build")).resolves.toBe(true);

  expect(lastReloadTarget()).toBe("older-build");
  expect(loadAsRollback()).toMatchObject({
    caret: 4,
    cited: [{ excerpt: "quoted" }],
    text: "kept",
  });
  expect(JSON.parse(tabStore.read(ASK_CARRY_KEY) ?? "null")).toEqual([ASK]);
});

it("hands only citations to an old reader even if local base writes are refused", async () => {
  const setItem = Storage.prototype.setItem;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (this === window.localStorage) {
      throw new DOMException("Storage full", "QuotaExceededError");
    }
    setItem.call(this, key, value);
  });
  composerDrafts.save(CHAT, { ...DRAFT, caret: 0, text: "" });

  await expect(carryAcrossReload("older-build")).resolves.toBe(true);
  expect(loadAsRollback()).toMatchObject({ caret: 0, cited: [{ excerpt: "quoted" }], text: "" });
  expect(browserStore.read(CHAT_STORAGE_KEY)).toBeNull();
});

it("does not reload an old reader onto a sent draft whose deletion was refused", async () => {
  composerDrafts.save(CHAT, DRAFT);
  const removeItem = Storage.prototype.removeItem;
  const refuse = vi.spyOn(Storage.prototype, "removeItem").mockImplementation(function (
    this: Storage,
    key,
  ) {
    if (this === window.localStorage && key === CHAT_STORAGE_KEY) {
      throw new DOMException("Storage unavailable", "SecurityError");
    }
    removeItem.call(this, key);
  });
  composerDrafts.forget(CHAT);

  await expect(carryAcrossReload("older-build")).resolves.toBe(false);
  expect(lastReloadTarget()).toBeNull();
  expect(composerDrafts.load(CHAT)).toBeNull();
  expect(loadAsRollback()).toMatchObject({ text: "kept" });

  refuse.mockRestore();
  await expect(carryAcrossReload("older-build")).resolves.toBe(true);
  expect(loadAsRollback()).toBeNull();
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
