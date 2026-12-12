import { describe, expect, it } from "vitest";
import { currentInboxSearch, inboxSearch } from "./routeSearch";

describe("the Inbox's search", () => {
  it("reads a bad page or page size as the default", () => {
    expect(inboxSearch.parse({ page: "0", size: "7" })).toMatchObject({
      page: undefined,
      size: undefined,
    });
    expect(inboxSearch.parse({ page: "3" }).page).toBe(3);
  });

  it("leaves a current link alone", () => {
    expect(currentInboxSearch({ f: "state:in_progress" })).toBeNull();
  });

  it("sends a link filtering on investigating on with in_progress", () => {
    expect(currentInboxSearch({ f: "state:open,investigating;x:y" })).toEqual({
      f: "state:open,in_progress;x:y",
    });
  });

  it("drops Show closed", () => {
    expect(currentInboxSearch({ closed: 1, f: "a:b" })).toEqual({ f: "a:b" });
  });
});
