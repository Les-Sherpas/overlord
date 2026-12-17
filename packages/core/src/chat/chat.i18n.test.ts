import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n/language";
import { deliverySaid } from "./delivery";

afterEach(() => setLanguage("en"));

describe("the chat's French", () => {
  it("words each destination in the current language", () => {
    expect(deliverySaid("queue")).toBe("queues after this turn");
    setLanguage("fr");
    expect(deliverySaid("queue")).toBe("met en file d'attente après ce tour");
  });
});
