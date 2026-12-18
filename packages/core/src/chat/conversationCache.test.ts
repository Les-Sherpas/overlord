import { describe, expect, it } from "vitest";
import { createConversationCache } from "./conversationCache";
import { initial } from "./fold";

const held = (cursor: string) => ({
  chat: initial([]),
  cursor,
  page: { above: 0, before: null, dropped: null, lines: 0 },
});

describe("createConversationCache", () => {
  it("holds the last `limit` conversations kept, dropping the least recently kept", () => {
    const cache = createConversationCache(2);
    cache.keep("perso", "ann", held("a"));
    cache.keep("perso", "bob", held("b"));
    cache.keep("perso", "ann", held("a2"));
    cache.keep("perso", "cid", held("c"));
    expect(cache.conversation("perso", "bob")).toBeNull();
    expect(cache.conversation("perso", "ann")?.cursor).toBe("a2");
    expect(cache.conversation("perso", "cid")?.cursor).toBe("c");
    expect(cache.conversation("work", "ann")).toBeNull();
  });

  it("forgets a conversation and where its log was scrolled", () => {
    const cache = createConversationCache(2);
    cache.keep("perso", "ann", held("a"));
    cache.keepScroll("perso", "ann", 120);
    cache.forget("perso", "ann");
    expect(cache.conversation("perso", "ann")).toBeNull();
    expect(cache.scrollTop("perso", "ann")).toBeNull();
  });
});
