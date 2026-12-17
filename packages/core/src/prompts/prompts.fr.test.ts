import type { PromptBlock, WorkspaceListing } from "@overlord/api/client/types.gen";
import { blastOf, PARTS } from "@overlord/api/testing/roles";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n/language";
import { randomName } from "../setup/steps";
import { blockPieces } from "./finalPrompt";
import { countsText, sessionsText } from "./roles";

beforeEach(() => setLanguage("fr"));
afterEach(() => setLanguage("en"));

const part = (id: string) => PARTS.find((p) => p.id === id) as (typeof PARTS)[number];

describe("Settings → Roles in French", () => {
  it("agrees each count with its number, one for 0 and 1", () => {
    expect(countsText(part("worker"), 2)).toBe(
      "4 règles · 1 à vous · 1 désactivée · 2 désactivées ici",
    );
    expect(countsText(part("peers"), 0)).toBe("1 règle · 1 générée");
  });

  it("says the sessions a save reaches, the lone one apart", () => {
    expect(sessionsText(blastOf("merge", "slot-ready"))).toBe(
      "2 avec effet immédiat · 4 à leur prochaine affectation · les 6 à leur prochain démarrage",
    );
  });
});

describe("a live prompt's labels in French", () => {
  it("drops omp's English label when it only repeats the kind", () => {
    const text = "Base. Context.";
    const block: PromptBlock = {
      spans: [
        { end: 5, kind: "base", label: "base prompt", start: 0 },
        { end: text.length, kind: "project-context", label: "project context", start: 6 },
      ],
      text,
    };
    expect(blockPieces(block, 0).map((piece) => piece.label)).toEqual([
      "omp · prompt de base",
      "omp · contexte du projet",
    ]);
  });
});

describe("a name picked for a new workspace in French", () => {
  it("puts the adjective after the noun", () => {
    const taken: WorkspaceListing[] = [];
    expect(randomName(taken, () => 0)).toBe("Port ambré");
  });
});
