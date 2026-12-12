import { describe, expect, it } from "vitest";
import type { StringStore } from "../stringStore";
import { toPending } from "./cite";
import { createDraftStore, type Draft, draftKey, parseDraft } from "./draft";

function memoryStore(): StringStore & { readonly values: Map<string, string> } {
  const values = new Map<string, string>();
  return {
    read: (key) => values.get(key) ?? null,
    values,
    write: (key, value) => {
      if (value === null) {
        values.delete(key);
      } else {
        values.set(key, value);
      }
      return true;
    },
  };
}

const EXCERPT = toPending({ excerpt: "excerpt", source: { at: null, author: "user", key: null } });

const EMPTY: Draft = { caret: 0, cited: [], files: [], images: [], refs: [], text: "" };

const ALPHA = draftKey("perso", "alpha");
const BETA = draftKey("perso", "beta");

describe("a chat's kept draft", () => {
  it("comes back as it was left, images and excerpts included, within the visit", () => {
    const drafts = createDraftStore(memoryStore());
    const image = new Blob(["png"], { type: "image/png" });
    const draft: Draft = {
      caret: 5,
      cited: [EXCERPT],
      files: [{ id: 1, name: "a.txt", path: "/up/a.txt", size: 3, type: "text/plain" }],
      images: [image],
      refs: [],
      text: "hello world",
    };
    drafts.save(ALPHA, draft);
    expect(drafts.load(ALPHA)).toBe(draft);
  });

  it("never reaches another chat, nor the same session name in another workspace", () => {
    const drafts = createDraftStore(memoryStore());
    drafts.save(ALPHA, { ...EMPTY, caret: 2, text: "to alpha" });
    drafts.save(BETA, { ...EMPTY, caret: 1, text: "to beta" });
    expect(drafts.load(ALPHA)?.text).toBe("to alpha");
    expect(drafts.load(BETA)?.text).toBe("to beta");
    expect(drafts.load(draftKey("work", "alpha"))).toBeNull();
  });

  it("is forgotten once it empties, as a send leaves it, in memory and in the store", () => {
    const store = memoryStore();
    const drafts = createDraftStore(store);
    drafts.save(ALPHA, { ...EMPTY, caret: 3, text: "hey" });
    drafts.save(ALPHA, EMPTY);
    expect(drafts.load(ALPHA)).toBeNull();
    expect(createDraftStore(store).load(ALPHA)).toBeNull();
    expect(store.values.size).toBe(0);
  });

  it("survives a reload with its text, caret, chips and stored files, not its images or excerpts", () => {
    const store = memoryStore();
    const chip = { chip: { kind: "file", path: "src/a.ts" }, end: 6, start: 0 } as const;
    createDraftStore(store).save(ALPHA, {
      caret: 4,
      cited: [EXCERPT],
      files: [
        { id: 2, name: "b.log", path: "/up/b.log", size: 9, type: "" },
        { id: 3, name: "c.mp4", path: null, size: 99, type: "video/mp4" },
      ],
      images: [new Blob(["png"])],
      refs: [chip],
      text: "\u2003\u2060a.ts look",
    });
    expect(createDraftStore(store).load(ALPHA)).toEqual({
      caret: 4,
      cited: [],
      files: [{ id: 2, name: "b.log", path: "/up/b.log", size: 9, type: "" }],
      images: [],
      refs: [chip],
      text: "\u2003\u2060a.ts look",
    });
  });

  it("is all forgotten on sign-out, those of an earlier visit too, leaving nothing in the store", () => {
    const store = memoryStore();
    createDraftStore(store).save(ALPHA, { ...EMPTY, caret: 1, text: "old" });
    const drafts = createDraftStore(store);
    drafts.save(BETA, { ...EMPTY, caret: 1, text: "new" });
    drafts.clearAll();
    expect(drafts.load(ALPHA)).toBeNull();
    expect(drafts.load(BETA)).toBeNull();
    expect(store.values.size).toBe(0);
  });

  it("keeps this visit's drafts when the store refuses", () => {
    const refusing: StringStore = { read: () => null, write: () => false };
    const drafts = createDraftStore(refusing);
    drafts.save(ALPHA, { ...EMPTY, caret: 2, text: "hi" });
    expect(drafts.load(ALPHA)?.text).toBe("hi");
  });
});

describe("a stored draft read back", () => {
  it("is none when absent, cleared, unreadable or of another shape", () => {
    expect(parseDraft(null)).toBeNull();
    expect(parseDraft("")).toBeNull();
    expect(parseDraft("{nope")).toBeNull();
    expect(parseDraft(JSON.stringify({ text: 3 }))).toBeNull();
    expect(parseDraft(JSON.stringify({ caret: 0, files: [], refs: [], text: "" }))).toBeNull();
  });

  it("keeps its caret inside the text and drops a chip that reaches past it", () => {
    const parsed = parseDraft(
      JSON.stringify({
        caret: 40,
        files: [],
        refs: [{ chip: { kind: "command", name: "compact" }, end: 30, start: 0 }],
        text: "short",
      }),
    );
    expect(parsed).toMatchObject({ caret: 5, refs: [], text: "short" });
  });
});

describe("a draft carried across an upgrade reload", () => {
  it("keeps its images and excerpts on the next page, once", async () => {
    const tab = memoryStore();
    const local = memoryStore();
    const before = createDraftStore(local);
    const image = new Blob([new Uint8Array([1, 2, 3])], { type: "image/png" });
    before.save(ALPHA, { ...EMPTY, images: [image], text: "about this", cited: [EXCERPT] });
    expect(before.unkept()).toBe(true);
    await expect(before.carry(tab)).resolves.toBe(true);

    const after = createDraftStore(local);
    after.restoreCarried(tab);
    const restored = after.load(ALPHA);
    expect(restored?.text).toBe("about this");
    expect(restored?.cited.map((c) => c.excerpt)).toEqual(["excerpt"]);
    expect(restored?.images).toHaveLength(1);
    expect(restored?.images[0]?.type).toBe("image/png");
    const bytes = await restored?.images[0]?.arrayBuffer();
    expect(new Uint8Array(bytes ?? new ArrayBuffer(0))).toEqual(new Uint8Array([1, 2, 3]));

    after.restoreCarried(tab);
    expect(after.load(ALPHA)?.images).toHaveLength(1);
  });
});
