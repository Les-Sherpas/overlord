import { describe, expect, it } from "vitest";
import { allowlistWrite } from "./allowlist";

describe("the write an allowlist's change makes", () => {
  const mum = { id: "1@s.whatsapp.net", label: "Mum" };
  const dad = { id: "2@s.whatsapp.net", label: "Dad" };

  it("adds a chat with its label, a Slack channel by its name alone", () => {
    expect(allowlistWrite("whatsapp", [mum], [mum, dad])).toBe("+2@s.whatsapp.net Dad");
    expect(allowlistWrite("imessage", [], [dad])).toBe("+2@s.whatsapp.net Dad");
    expect(allowlistWrite("slack", [], [{ id: "general", label: "general" }])).toBe("+general");
  });

  it("drops a chat by its id", () => {
    expect(allowlistWrite("whatsapp", [mum, dad], [dad])).toBe("-1@s.whatsapp.net");
  });

  it("writes nothing when the chips are what they were", () => {
    expect(allowlistWrite("whatsapp", [mum], [mum])).toBeNull();
  });
});
