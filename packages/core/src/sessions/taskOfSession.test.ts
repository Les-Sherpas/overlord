import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import { taskOfSession } from "./taskOfSession";

describe("taskOfSession", () => {
  it("names the open ticket a session runs now, its oldest, not one queued behind it or one it closed", () => {
    const later = {
      ...fixture.table.subjects[0],
      created: "2027-01-15T09:00:00Z",
      slug: "fix-logout",
      title: "Fix the logout",
    };
    const panel = snapshotOf({
      ...fixture,
      table: { ...fixture.table, subjects: [later, ...fixture.table.subjects] },
    });
    expect(taskOfSession(panel, "Ann")?.title).toBe("Fix the login redirect");
    // Cy's only ticket is closed; the main session holds none.
    expect(taskOfSession(panel, "Cy")).toBeNull();
    expect(taskOfSession(panel, "Lead")).toBeNull();
  });
});
