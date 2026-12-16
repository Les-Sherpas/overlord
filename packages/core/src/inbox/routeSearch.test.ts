import { describe, expect, it } from "vitest";
import { currentInboxSearch, inboxSearch } from "./routeSearch";

describe("the Messages page's search", () => {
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

  it("sends an old Messages page link filtering on its reply states on with Needs reply, its words kept", () => {
    expect(
      currentInboxSearch({ f: "state:answer;source:slack", q: "refund", sort: "state" }),
    ).toEqual({
      f: "band:needs,hand,later;source:slack,gmail-work,gmail-perso,whatsapp,imessage",
      group: "reply",
      q: "refund",
      sort: "-age",
    });
  });

  it("drops Show closed", () => {
    expect(currentInboxSearch({ closed: 1, f: "a:b" })).toEqual({ f: "a:b" });
  });
});
