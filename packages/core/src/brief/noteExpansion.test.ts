import type { PinView } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { hasDetails, noteBody, noteExpansionKey, startsExpanded } from "./noteExpansion";

const pin = (
  fields: Partial<PinView>,
): Pick<PinView, "cmd" | "created" | "id" | "level" | "links" | "text" | "title"> => ({
  cmd: null,
  created: null,
  id: "A",
  level: "NONE",
  links: [],
  text: "",
  title: "Mac is offline",
  ...fields,
});

describe("noteExpansion", () => {
  it("keeps the same id and instant one key and another workspace's note of that id apart", () => {
    expect(noteExpansionKey(pin({ created: "2027-01-15T08:00:07Z", id: "A" }))).toBe(
      "A@2027-01-15T08:00:07Z",
    );
    expect(noteExpansionKey(pin({ created: null, id: "A" }))).not.toBe(
      noteExpansionKey(pin({ created: "2027-01-15T08:00:07Z", id: "A" })),
    );
  });

  it("starts a CRITICAL note, or one pinned a moment ago, open and every other note collapsed", () => {
    const now = Date.parse("2027-01-15T08:10:00Z");
    expect(startsExpanded({ created: null, level: "CRITICAL" }, now)).toBe(true);
    for (const level of ["HIGH", "MEDIUM", "LOW", "NONE"]) {
      expect(startsExpanded({ created: "2027-01-15T08:00:00Z", level }, now)).toBe(false);
    }
    expect(startsExpanded({ created: "2027-01-15T08:09:30Z", level: "LOW" }, now)).toBe(true);
  });

  it("has details to open for a body, a command or a link, and none for a title alone", () => {
    expect(hasDetails(pin({ text: "- a" }))).toBe(true);
    expect(hasDetails(pin({ cmd: "just go" }))).toBe(true);
    expect(hasDetails(pin({ links: ["https://example.org"] }))).toBe(true);
    expect(hasDetails(pin({}))).toBe(false);
  });

  it("never shows a body paragraph that is the title, however it is punctuated or marked up", () => {
    const body = (text: string) => noteBody(pin({ text }));
    expect(body("Mac is offline\n\nIt did not come back.")).toBe("It did not come back.");
    expect(body("**Mac is offline.**\n\nIt did not come back.")).toBe("It did not come back.");
    expect(body("Mac is offline")).toBe("");
    expect(body("It did not come back.\n\nMac is offline")).toBe(
      "It did not come back.\n\nMac is offline",
    );
    expect(hasDetails(pin({ text: "Mac is offline" }))).toBe(false);
  });
});
