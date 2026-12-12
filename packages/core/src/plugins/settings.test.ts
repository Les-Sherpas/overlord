import type { SettingDecl } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { draftOf, parseDraft } from "./settings";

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
  it("writes a text that fits its pattern and length, and null for an empty field", () => {
    expect(parseDraft(text, "org/9")).toEqual({ ok: true, value: "org/9" });
    expect(parseDraft(text, "")).toEqual({ ok: true, value: null });
    expect(parseDraft(text, "no slash")).toMatchObject({
      message: expect.stringContaining("Must match"),
      ok: false,
    });
    expect(parseDraft(text, "organisation/99")).toMatchObject({
      message: "At most 12 characters.",
      ok: false,
    });
  });

  it("writes a number inside its bounds and steps", () => {
    expect(parseDraft(number, "7")).toEqual({ ok: true, value: 7 });
    expect(parseDraft(number, " ")).toEqual({ ok: true, value: null });
    for (const bad of ["0", "31", "2.5", "abc"]) {
      expect(parseDraft(number, bad).ok, bad).toBe(false);
    }
  });
});

describe("draftOf", () => {
  it("shows a stored value as text and nothing for a null", () => {
    expect(draftOf(text, "org/9")).toBe("org/9");
    expect(draftOf(text, null)).toBe("");
    expect(draftOf(number, 7)).toBe("7");
  });
});
