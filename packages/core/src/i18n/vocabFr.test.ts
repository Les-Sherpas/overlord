import { readFileSync } from "node:fs";
import { expect, it } from "vitest";
import { stateWord, word } from "../vocab";
import { setLanguage } from "./language";
import { VOCAB_FR } from "./vocabFr";

it("holds the French default of every term overlordd has, as vocab.rs spells it", () => {
  const rust = readFileSync(
    new URL("../../../../crates/overlord/src/vocab.rs", import.meta.url),
    "utf8",
  );
  const found = Object.fromEntries(
    [...rust.matchAll(/=> "([a-z._-]+)" = "[^"]*" \/ "([^"]*)"/gu)].map(([, id, fr]) => [id, fr]),
  );
  expect({ ...VOCAB_FR, ask: undefined }).toEqual({ ...found, ask: undefined });
});

it("says a term the snapshot lacks in the panel's language", () => {
  expect(word({}, "ticket", { many: true })).toBe("tasks");
  expect(word({}, "ask")).toBe("ask");
  setLanguage("fr");
  try {
    expect(word({}, "ticket", { many: true })).toBe("tâches");
    expect(word({}, "main-session", { sentence: true })).toBe("Session principale");
    expect(word({ ticket: { many: "quêtes", one: "quête" } }, "ticket")).toBe("quête");
    expect(stateWord({}, "todo", "done")).toBe("faite");
  } finally {
    setLanguage("en");
  }
});
