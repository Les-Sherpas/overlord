import type { TableTicket } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { stalledReason } from "./stagnation";

const OPEN: TableTicket = {
  session: "w1",
  closed: null,
  created: "2027-01-15T08:00:00Z",
  id: "BG",
  level: "NONE",
  slug: "install-cats",
  title: "Install the cats",
};

describe("stalledReason", () => {
  it("is the stagnant alert's detail, whatever other alerts the ticket has", () => {
    const alerts = [
      { kind: "wait-released", since: null, detail: "w1 idle since its wait was released" },
      {
        kind: "stagnant",
        since: "2027-01-15T09:00:00Z",
        detail: "run_process `cargo test` idle and silent for 12m",
      },
    ];
    expect(stalledReason({ ...OPEN, alerts })).toBe(
      "run_process `cargo test` idle and silent for 12m",
    );
  });

  it("is null for a ticket with no alert or only other ones", () => {
    expect(stalledReason(OPEN)).toBeNull();
    expect(
      stalledReason({
        ...OPEN,
        alerts: [{ kind: "stall", since: null, detail: "idle since 09:00" }],
      }),
    ).toBeNull();
  });
});
