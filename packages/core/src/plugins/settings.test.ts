import type { SettingDecl, SettingSuggestion } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { draftOf, parseDraft, rankSuggestions, suggestionOf } from "./settings";

const text: SettingDecl = {
  key: "board",
  max: 12,
  pattern: "^[^/]+/[0-9]+$",
  title: "Board",
  type: "text",
};
const number: SettingDecl = {
  key: "days",
  max: 30,
  min: 1,
  step: 1,
  title: "Days",
  type: "number",
};

describe("parseDraft", () => {
  it("parses text within the length limit and null for an empty field", () => {
    expect(parseDraft(text, "org/9")).toEqual({ ok: true, value: "org/9" });
    expect(parseDraft(text, "")).toEqual({ ok: true, value: null });
    expect(parseDraft(text, "organisation/99")).toMatchObject({
      message: "At most 12 characters.",
      ok: false,
    });
  });

  it("leaves Rust pattern validation to the daemon without blocking the draft", () => {
    expect(parseDraft({ ...text, pattern: "(?i)^org/[0-9]+$" }, "ORG/9")).toEqual({
      ok: true,
      value: "ORG/9",
    });
    expect(parseDraft(text, "no slash")).toEqual({ ok: true, value: "no slash" });
  });

  it("writes a number inside its bounds and steps", () => {
    expect(parseDraft(number, "7")).toEqual({ ok: true, value: 7 });
    expect(parseDraft(number, " ")).toEqual({ ok: true, value: null });
    for (const bad of ["0", "31", "2.5", "abc"]) {
      expect(parseDraft(number, bad).ok, bad).toBe(false);
    }
  });
});

const project = (value: string, label: string): SettingSuggestion => ({
  detail: value,
  label,
  value,
});
const PROJECTS = [
  project("loup/2", "Home"),
  project("Les-Sherpas/14", "Roadmap 2027"),
  project("Les-Sherpas/4", "Product board"),
  project("acme/4", "Support queue"),
];
const values = (query: string) => rankSuggestions(PROJECTS, query).map((s) => s.value);

describe("rankSuggestions", () => {
  it("keeps every suggestion in order for an empty query", () => {
    expect(values("")).toEqual(PROJECTS.map((s) => s.value));
    expect(values("   ")).toEqual(PROJECTS.map((s) => s.value));
  });

  it("matches the title, the owner and the number, closest first", () => {
    expect(values("product")).toEqual(["Les-Sherpas/4"]);
    expect(values("sherpas")).toEqual(["Les-Sherpas/14", "Les-Sherpas/4"]);
    expect(values("4")).toEqual(["Les-Sherpas/4", "acme/4", "Les-Sherpas/14"]);
    expect(values("#4")).toEqual(values("4"));
    expect(values("les-sherpas/4")).toEqual(["Les-Sherpas/4"]);
    expect(values("pb")).toEqual(["Les-Sherpas/4"]);
  });

  it("holds every word", () => {
    expect(values("sherpas 4")).toEqual(["Les-Sherpas/4", "Les-Sherpas/14"]);
    expect(values("4 sherpas")).toEqual(["Les-Sherpas/4", "Les-Sherpas/14"]);
    expect(values("sherpas roadmap")).toEqual(["Les-Sherpas/14"]);
    expect(values("acme board")).toEqual([]);
  });

  it("never matches letters strewn across a title", () => {
    expect(values("hoe")).toEqual([]);
  });
});

describe("suggestionOf", () => {
  it("finds the suggestion a typed value names, in any case", () => {
    expect(suggestionOf(PROJECTS, "les-sherpas/4")?.label).toBe("Product board");
    expect(suggestionOf(PROJECTS, "les-sherpas/40")).toBeUndefined();
  });
});

describe("draftOf", () => {
  it("shows a stored value as text and nothing for a null", () => {
    expect(draftOf(text, "org/9")).toBe("org/9");
    expect(draftOf(text, null)).toBe("");
    expect(draftOf(number, 7)).toBe("7");
  });
});
