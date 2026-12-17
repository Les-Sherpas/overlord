import type { Said } from "@overlord/api/client/types.gen";
import { afterEach, expect, it } from "vitest";
import { setLanguage } from "./language";
import { saidText } from "./said";

afterEach(() => setLanguage("en"));

const part = (template: string, params: Record<string, string> = {}) => ({ params, template });
const said = (
  template: string,
  params: Record<string, string> = {},
  parts: Said["parts"] = {},
): Said => ({
  params,
  parts,
  template,
});

it("reads as overlordd wrote it in English, and in French for a shape with none", () => {
  const sentence = said("Waiting on you");
  expect(saidText(sentence, "Waiting on you")).toBe("Waiting on you");
  setLanguage("fr");
  expect(
    saidText(
      said("A shape added with no French {x}", { x: "1" }),
      "A shape added with no French 1",
    ),
  ).toBe("A shape added with no French 1");
  expect(saidText(sentence, "Waiting on you")).toBe("Vous attend");
});

it("says a sentence's parameters, parts and terms in French", () => {
  setLanguage("fr");
  const first = part("{what} to merge", { what: "o/r#7" });
  const more = part(" +{n}", { n: "2" });
  expect(
    saidText(
      said("Waiting for {first}{more}", {}, { first: [first], more: [more] }),
      "Waiting for o/r#7 to merge +2",
    ),
  ).toBe("En attente\u00a0: la fusion de o/r#7 +2");
  expect(saidText(said("Session {session} is gone", { session: "Ann" }), "")).toBe(
    "Session Ann disparue",
  );
  expect(
    saidText(said("{pr}'s review waits for a free pool reviewer.", { pr: "its session" }), ""),
  ).toBe("La relecture de sa session attend un relecteur libre du pool.");
});
