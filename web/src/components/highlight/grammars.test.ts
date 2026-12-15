import { LANGS } from "@overlord/core/files/highlight/languages";
import { describe, expect, it } from "vitest";
import { GRAMMARS } from "./grammars";

describe("the highlighter's grammars", () => {
  it("has one for every language it names, and no other", () => {
    expect(Object.keys(GRAMMARS).sort()).toEqual([...LANGS].sort());
  });

  it("loads each as registrations whose own entry is the language it is filed under", async () => {
    for (const [lang, load] of Object.entries(GRAMMARS)) {
      const grammar = (await load()).default;
      const own = grammar.find((g) => g.name === lang);
      expect(own, lang).toBeDefined();
      expect(own?.scopeName, lang).toMatch(/^[a-z]+(\.[a-z0-9+-]+)+$/);
    }
  }, 30_000);
});
