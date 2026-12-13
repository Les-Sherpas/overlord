import type { UsageStatus } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { accountRows, arrangedRows, movedTo, signInCodeError } from "./accounts";
import type { UsageAccount } from "./useUsage";

const usage = (key: string | undefined, label: string | null): UsageAccount => ({
  fiveHour: null,
  label,
  lastError: null,
  sevenDay: { resetsAt: null, usedPct: 10 },
  stale: false,
  ...(key === undefined ? {} : { key }),
});

function status(
  accounts: NonNullable<UsageStatus["status"]>["accounts"],
  rows: readonly UsageAccount[],
): UsageStatus["status"] {
  return {
    proxyRunning: true,
    usage: {
      accounts: [...rows],
      lockout: null,
      pace: { short: null, sustainable: null },
      pool: { approx: false, nextResetAt: null, staleSince: null, usedPct: 10 },
      projection: { at: null, state: "collecting", usedPctAtReset: null },
    },
    ...(accounts === undefined ? {} : { accounts }),
  };
}

describe("accountRows", () => {
  it("lists Mimic's accounts in its order, an off one without usage, each lit by its place in the usage", () => {
    const rows = accountRows(
      status(
        [
          { enabled: true, id: "2", label: "Home" },
          { enabled: false, id: "5", label: "Spare" },
          { enabled: true, id: "1", label: "Work" },
        ],
        [usage("acct-1", "Work - 20x"), usage("acct-2", "Home - 5x")],
      ),
    );
    expect(rows.map((r) => [r.id, r.label, r.enabled, r.usageIndex])).toEqual([
      ["2", "Home - 5x", true, 1],
      ["5", "Spare", false, null],
      ["1", "Work - 20x", true, 0],
    ]);
    expect(rows[1]?.usage).toBeNull();
  });

  it("keeps usage no account names, with no controls, after Mimic's accounts", () => {
    const rows = accountRows(
      status(
        [{ enabled: true, id: "1", label: "" }],
        [usage("acct-9", null), usage("acct-1", null)],
      ),
    );
    expect(rows.map((r) => [r.id, r.label, r.usageIndex])).toEqual([
      ["1", "unnamed account", 1],
      [null, "unnamed account", 0],
    ]);
  });

  it("gives a Mimic that names no accounts its usage rows alone, none of them switchable", () => {
    const rows = accountRows(status(undefined, [usage(undefined, "Work")]));
    expect(rows).toEqual([
      {
        enabled: true,
        id: null,
        key: "usage-0",
        label: "Work",
        usage: usage(undefined, "Work"),
        usageIndex: 0,
      },
    ]);
    expect(accountRows(null)).toEqual([]);
  });
});

describe("signInCodeError", () => {
  it("takes the code the page shows, both halves around the #", () => {
    expect(signInCodeError("  abc#def \n")).toBeNull();
  });

  it("asks for a code, then for its whole", () => {
    expect(signInCodeError(" ")).toBe("Paste the code the sign-in page shows.");
    expect(signInCodeError("abc")).toBe("Paste the whole code, with the part after #.");
    expect(signInCodeError("abc#")).toBe("Paste the whole code, with the part after #.");
    expect(signInCodeError("#def")).toBe("Paste the whole code, with the part after #.");
  });
});
