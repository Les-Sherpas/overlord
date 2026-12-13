import type { UsageStatus } from "@overlord/api/client/types.gen";
import {
  zPatchApiMimicAccountsByIdBody,
  zPostApiMimicAccountsSignInFinishBody,
} from "@overlord/api/client/zod.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Usage } from "./Usage";

const NOW = Date.UTC(2026, 11, 13, 12);

interface Account {
  readonly id: string;
  readonly label: string;
  enabled: boolean;
}

/** Mimic's pool as overlordd relays it: the accounts, and usage for each one that is on. */
function answerOf(pool: readonly Account[], named = true): UsageStatus {
  return {
    at: NOW,
    status: {
      proxyRunning: true,
      ...(named
        ? { accounts: pool.map(({ id, label, enabled }) => ({ enabled, id, label })) }
        : {}),
      usage: {
        accounts: pool
          .filter((a) => a.enabled)
          .map((a) => ({
            fiveHour: null,
            key: `acct-${a.id}`,
            label: a.label,
            lastError: null,
            sevenDay: { resetsAt: null, usedPct: 20 },
            stale: false,
          })),
        lockout: null,
        pace: { short: null, sustainable: null },
        pool: { approx: false, nextResetAt: null, staleSince: null, usedPct: 20 },
        projection: { at: null, state: "collecting", usedPctAtReset: null },
      },
    },
  };
}

let pool: Account[];
let calls: Call[];
let refuse: string | null;

function refused(): Response | null {
  return refuse === null ? null : Response.json({ error: refuse }, { status: 502 });
}

beforeEach(() => {
  pool = [
    { enabled: true, id: "1", label: "Work" },
    { enabled: true, id: "2", label: "Home" },
  ];
  refuse = null;
  calls = serve({
    "DELETE /api/mimic/accounts/:id": ({ params }) => {
      if (refuse === null) {
        pool = pool.filter((a) => a.id !== params.id);
      }
      return refused() ?? answerOf(pool);
    },
    "GET /api/usage/status": () => answerOf(pool),
    "PATCH /api/mimic/accounts/:id": ({ params, body }) => {
      const account = pool.find((a) => a.id === params.id);
      if (refuse === null && account !== undefined) {
        account.enabled = zPatchApiMimicAccountsByIdBody.parse(body).enabled;
      }
      return refused() ?? answerOf(pool);
    },
    "POST /api/mimic/accounts/sign-in": () =>
      refused() ?? { url: "https://claude.example/oauth/authorize?state=s1" },
    "POST /api/mimic/accounts/sign-in/finish": ({ body }) => {
      const { code, label } = zPostApiMimicAccountsSignInFinishBody.parse(body);
      if (!code.endsWith("#s1")) {
        return Response.json(
          { error: "Mimic: the pasted state does not match this sign-in" },
          { status: 400 },
        );
      }
      pool = [...pool, { enabled: true, id: "n3", label: label ?? "Anthropic" }];
      return answerOf(pool);
    },
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

async function openPanel() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <Usage project="/test/workspace" />
    </QueryClientProvider>,
  );
  await userEvent.click(await screen.findByRole("button", { name: /^Subscription Usage/u }));
  return screen.findByTestId("usage-accounts");
}

const writes = () =>
  calls.filter((c) => c.method !== "GET").map((c) => [c.method, c.path, c.body ?? null]);

describe("the Usage panel's accounts", () => {
  it("adds an account: the sign-in page opens in a new tab, the pasted code finishes it, the list shows it", async () => {
    const tab = { close: vi.fn(), location: { href: "" }, opener: {} as object | null };
    vi.stubGlobal(
      "open",
      vi.fn(() => tab),
    );
    const list = await openPanel();
    await userEvent.click(screen.getByRole("button", { name: "Add account" }));
    const dialog = await screen.findByRole("dialog", { name: "Add a Mimic account" });
    await userEvent.click(within(dialog).getByRole("button", { name: "Open the sign-in page" }));
    await waitFor(() =>
      expect(tab.location.href).toBe("https://claude.example/oauth/authorize?state=s1"),
    );
    expect(tab.opener).toBeNull();
    expect(within(dialog).getByRole("link", { name: "Open it again" }).getAttribute("href")).toBe(
      "https://claude.example/oauth/authorize?state=s1",
    );

    const code = within(dialog).getByLabelText("Code");
    await userEvent.type(code, "abc");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add account" }));
    expect(within(dialog).getByRole("alert").textContent).toBe(
      "Paste the whole code, with the part after #.",
    );
    await userEvent.type(code, "#s9");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add account" }));
    expect((await within(dialog).findByRole("alert")).textContent).toBe(
      "Mimic: the pasted state does not match this sign-in",
    );

    await userEvent.clear(code);
    await userEvent.type(code, "abc#s1");
    await userEvent.type(within(dialog).getByLabelText("Name"), " Spare ");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add account" }));
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "Add a Mimic account" })).toBeNull(),
    );
    expect(within(list).getByText("Spare")).toBeTruthy();
    expect(writes()).toEqual([
      ["POST", "/api/mimic/accounts/sign-in", null],
      ["POST", "/api/mimic/accounts/sign-in/finish", { code: "abc#s9" }],
      ["POST", "/api/mimic/accounts/sign-in/finish", { code: "abc#s1", label: "Spare" }],
    ]);
    // The panel stayed open behind the dialog.
    expect(screen.getByTestId("usage-accounts")).toBe(list);
  });

  it("closes the prepared tab and says why when Mimic refuses to start a sign-in", async () => {
    const tab = { close: vi.fn(), location: { href: "" }, opener: {} };
    vi.stubGlobal(
      "open",
      vi.fn(() => tab),
    );
    refuse = "Mimic at http://hub.example serves no account routes";
    await openPanel();
    await userEvent.click(screen.getByRole("button", { name: "Add account" }));
    const dialog = await screen.findByRole("dialog", { name: "Add a Mimic account" });
    await userEvent.click(within(dialog).getByRole("button", { name: "Open the sign-in page" }));
    expect((await within(dialog).findByRole("alert")).textContent).toBe(refuse);
    expect(tab.close).toHaveBeenCalledOnce();
    expect(within(dialog).queryByLabelText("Code")).toBeNull();
  });

  it("switches an account off: it stays listed, says it is off, and its switch reads off", async () => {
    const list = await openPanel();
    await userEvent.click(within(list).getByRole("switch", { name: "Use Home" }));
    expect(await within(list).findByText("Off: Mimic sends it no request.")).toBeTruthy();
    expect(
      within(list).getByRole("switch", { name: "Use Home" }).getAttribute("aria-checked"),
    ).toBe("false");
    expect(writes()).toEqual([["PATCH", "/api/mimic/accounts/2", { enabled: false }]]);
  });

  it("removes an account only once the removal is confirmed, saying the credential goes too", async () => {
    const list = await openPanel();
    await userEvent.click(within(list).getByRole("button", { name: "Remove Work" }));
    const confirm = await screen.findByRole("alertdialog", { name: "Remove Work from Mimic?" });
    expect(confirm.textContent).toContain("Mimic deletes the account and its credential.");
    await userEvent.click(within(confirm).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(writes()).toEqual([]);

    await userEvent.click(within(list).getByRole("button", { name: "Remove Work" }));
    await userEvent.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove" }),
    );
    await waitFor(() => expect(within(list).queryByText("Work")).toBeNull());
    expect(writes()).toEqual([["DELETE", "/api/mimic/accounts/1", null]]);
  });

  it("shows Mimic's refusal of a switch above the list, the account unchanged", async () => {
    refuse = "Mimic did not answer";
    const list = await openPanel();
    await userEvent.click(within(list).getByRole("switch", { name: "Use Work" }));
    expect((await screen.findByRole("alert")).textContent).toBe("Mimic did not answer");
    expect(
      within(list).getByRole("switch", { name: "Use Work" }).getAttribute("aria-checked"),
    ).toBe("true");
  });

  it("scrolls the account list within the panel once it passes its height", async () => {
    const list = await openPanel();
    expect(list.className).toMatch(/\bmax-h-56\b/u);
    expect(list.className).toMatch(/\boverflow-y-auto\b/u);
  });

  it("offers no control for a Mimic that does not name its accounts", async () => {
    calls = serve({
      "GET /api/usage/status": () => answerOf(pool, false),
    });
    const list = await openPanel();
    expect(within(list).getByText("Work")).toBeTruthy();
    expect(within(list).queryByRole("switch")).toBeNull();
    expect(screen.queryByRole("button", { name: "Add account" })).toBeNull();
  });
});
