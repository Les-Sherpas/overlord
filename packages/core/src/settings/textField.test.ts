import type { SettingRow } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { keyboardOf, numberRefusal } from "./textField";

describe("numberRefusal", () => {
  it.each([
    ["0", "A whole number, at least 1."],
    ["2.5", "A whole number, at least 1."],
    ["abc", "A whole number, at least 1."],
    ["1", null],
    ["12", null],
    ["", null],
  ])("for a number with a floor of 1, %j is refused with %j", (value, reason) => {
    expect(numberRefusal({ k: "number", min: 1 }, value)).toBe(reason);
  });

  it("refuses nothing in a text field", () => {
    expect(numberRefusal({ k: "text" }, "0")).toBeNull();
  });
});

describe("keyboardOf", () => {
  const row = (id: string, control: SettingRow["control"]) => ({ control, id }) as SettingRow;

  it("types an address as it is, on the address keyboard", () => {
    expect(keyboardOf(row("vigie.url", { k: "text", mono: true }))).toEqual({
      autoCapitalize: "off",
      autoCorrect: "off",
      inputMode: "url",
      spellCheck: false,
    });
    expect(keyboardOf(row("otel.endpoint", { k: "text", mono: true })).inputMode).toBe("url");
  });

  it("types a path as it is, on the usual keyboard", () => {
    expect(keyboardOf(row("worktree.root", { k: "text", mono: true }))).toEqual({
      autoCapitalize: "off",
      autoCorrect: "off",
      spellCheck: false,
    });
  });

  it("leaves prose fields to the keyboard's own help", () => {
    expect(keyboardOf(row("workspace.name", { k: "text" }))).toEqual({});
  });
});
