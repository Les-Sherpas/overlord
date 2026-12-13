import type { UsageStatus } from "@overlord/api/client/types.gen";
import {
  zPatchApiMimicAccountsByIdBody,
  zPostApiMimicAccountsSignInFinishBody,
  zPutApiMimicAccountsOrderBody,
} from "@overlord/api/client/zod.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Usage } from "./Usage";

const NOW = Date.UTC(2026, 11, 13, 12);

interface Account {
  readonly id: string;
  label: string;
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
/** While set, a rename or a reorder waits for it before Mimic answers: what the panel shows meanwhile. */
let held: Promise<void> | null;

function hold(): () => void {
  // The web tsconfig's lib predates `Promise.withResolvers`.
  let release: () => void = () => undefined;
  held = new Promise<void>((resolve) => {
    release = resolve;
  });
  return release;
}

function refused(): Response | null {
  return refuse === null ? null : Response.json({ error: refuse }, { status: 502 });
}

beforeEach(() => {
  pool = [
    { enabled: true, id: "1", label: "Work" },
    { enabled: true, id: "2", label: "Home" },
  ];
  refuse = null;
  held = null;
  calls = serve({
    "DELETE /api/mimic/accounts/:id": ({ params }) => {
      if (refuse === null) {
        pool = pool.filter((a) => a.id !== params.id);
      }
      return refused() ?? answerOf(pool);
    },
    "GET /api/usage/status": () => answerOf(pool),
    "PATCH /api/mimic/accounts/:id": async ({ params, body }) => {
      await held;
      const account = pool.find((a) => a.id === params.id);
      const { enabled, label } = zPatchApiMimicAccountsByIdBody.parse(body);
      if (refuse === null && account !== undefined) {
        account.enabled = enabled ?? account.enabled;
        account.label = label ?? account.label;
      }
      return refused() ?? answerOf(pool);
    },
    "PUT /api/mimic/accounts/order": async ({ body }) => {
      await held;
      const { ids } = zPutApiMimicAccountsOrderBody.parse(body);
      if (refuse === null) {
        pool = ids.flatMap((id) => pool.filter((a) => a.id === id));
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
  vi.restoreAllMocks();
});

let queryClient: QueryClient;

async function openPanel() {
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <Usage project="/test/workspace" />
    </QueryClientProvider>,
  );
  await userEvent.click(await screen.findByRole("button", { name: /^Subscription Usage/u }));
  return screen.findByTestId("usage-accounts");
}

/** The 15 s refresh, now: the usage status read again, and its answer landed. */
async function refresh() {
  const reads = calls.filter((c) => c.method === "GET").length;
  await queryClient.invalidateQueries();
  await waitFor(() => expect(calls.filter((c) => c.method === "GET").length).toBe(reads + 1));
}

const writes = () =>
  calls.filter((c) => c.method !== "GET").map((c) => [c.method, c.path, c.body ?? null]);

/** The accounts' names in the order the list shows them. */
const shown = (list: HTMLElement) =>
  [...list.querySelectorAll<HTMLElement>("li[data-account-id]")].map(
    (li) => within(li).getByRole("button", { name: /^Rename / }).textContent,
  );

/** Each row 40px tall, from the top of the list, in the order the page now holds them. */
function layOutRows() {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (
    this: HTMLElement,
  ) {
    const at = [...(this.parentElement?.children ?? [])].indexOf(this);
    return DOMRect.fromRect({ height: 40, width: 300, x: 0, y: at * 40 });
  });
  // jsdom captures no pointer.
  Element.prototype.setPointerCapture = () => undefined;
}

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

  it("renames an account in place: Enter saves, and the new name shows at once", async () => {
    const list = await openPanel();
    await userEvent.click(within(list).getByRole("button", { name: "Rename Home" }));
    const field = within(list).getByRole("textbox", { name: "Name of Home" });
    expect(document.activeElement).toBe(field);
    const release = hold();
    await userEvent.clear(field);
    await userEvent.type(field, "  Family {Enter}");
    // Shown before Mimic answers.
    expect(shown(list)).toEqual(["Work", "Family"]);
    release();
    await waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()).toEqual([["PATCH", "/api/mimic/accounts/2", { label: "Family" }]]);
    await refresh();
    expect(shown(list)).toEqual(["Work", "Family"]);
  });

  it("saves a name when the field is left, and changes nothing for an empty or unchanged one", async () => {
    const list = await openPanel();
    await userEvent.click(within(list).getByRole("button", { name: "Rename Work" }));
    await userEvent.clear(within(list).getByRole("textbox", { name: "Name of Work" }));
    await userEvent.tab();
    await userEvent.click(within(list).getByRole("button", { name: "Rename Work" }));
    await userEvent.type(within(list).getByRole("textbox", { name: "Name of Work" }), "{Enter}");
    expect(writes()).toEqual([]);
    expect(shown(list)).toEqual(["Work", "Home"]);

    await userEvent.click(within(list).getByRole("button", { name: "Rename Work" }));
    await userEvent.type(within(list).getByRole("textbox", { name: "Name of Work" }), " 2");
    await userEvent.tab();
    await waitFor(() => expect(shown(list)).toEqual(["Work 2", "Home"]));
    expect(writes()).toEqual([["PATCH", "/api/mimic/accounts/1", { label: "Work 2" }]]);
  });

  it("puts the name back on Escape, sends nothing, and leaves the panel open", async () => {
    const list = await openPanel();
    await userEvent.click(within(list).getByRole("button", { name: "Rename Work" }));
    await userEvent.type(within(list).getByRole("textbox", { name: "Name of Work" }), "Gone");
    await userEvent.keyboard("{Escape}");
    expect(within(list).queryByRole("textbox")).toBeNull();
    expect(shown(list)).toEqual(["Work", "Home"]);
    expect(screen.getByTestId("usage-accounts")).toBe(list);
    expect(writes()).toEqual([]);
  });

  it("keeps a name being typed through a refresh of the list", async () => {
    const list = await openPanel();
    await userEvent.click(within(list).getByRole("button", { name: "Rename Home" }));
    const field = within(list).getByRole<HTMLInputElement>("textbox", { name: "Name of Home" });
    await userEvent.type(field, " office");
    await refresh();
    expect(within(list).getByRole<HTMLInputElement>("textbox").value).toBe("Home office");
    expect(document.activeElement).toBe(within(list).getByRole("textbox"));
  });

  it("puts the old name back and says why when Mimic refuses a rename", async () => {
    refuse = "Mimic: an account needs a name";
    const list = await openPanel();
    await userEvent.click(within(list).getByRole("button", { name: "Rename Work" }));
    const release = hold();
    await userEvent.type(within(list).getByRole("textbox", { name: "Name of Work" }), "!{Enter}");
    expect(shown(list)).toEqual(["Work!", "Home"]);
    release();
    expect((await screen.findByRole("alert")).textContent).toBe(refuse);
    expect(shown(list)).toEqual(["Work", "Home"]);
  });

  it("moves an account with the arrow keys on its handle, keeping the focus on it", async () => {
    const list = await openPanel();
    const handle = within(list).getByRole("button", { name: "Move Work" });
    handle.focus();
    await userEvent.keyboard("{ArrowUp}");
    expect(writes()).toEqual([]);
    await userEvent.keyboard("{ArrowDown}");
    expect(shown(list)).toEqual(["Home", "Work"]);
    expect(document.activeElement).toBe(within(list).getByRole("button", { name: "Move Work" }));
    expect(screen.getByText("Work moved to 2 of 2.")).toBeTruthy();
    await waitFor(() =>
      expect(writes()).toEqual([["PUT", "/api/mimic/accounts/order", { ids: ["2", "1"] }]]),
    );
    await refresh();
    expect(shown(list)).toEqual(["Home", "Work"]);
  });

  it("sends keyboard moves made while one is saving one at a time, the last one winning", async () => {
    pool = [...pool, { enabled: true, id: "3", label: "Spare" }];
    const list = await openPanel();
    const release = hold();
    within(list).getByRole("button", { name: "Move Spare" }).focus();
    await userEvent.keyboard("{ArrowUp}{ArrowUp}");
    expect(shown(list)).toEqual(["Spare", "Work", "Home"]);
    release();
    await waitFor(() => expect(writes()).toHaveLength(2));
    expect(writes()).toEqual([
      ["PUT", "/api/mimic/accounts/order", { ids: ["1", "3", "2"] }],
      ["PUT", "/api/mimic/accounts/order", { ids: ["3", "1", "2"] }],
    ]);
    await waitFor(() => expect(pool.map((a) => a.id)).toEqual(["3", "1", "2"]));
    expect(shown(list)).toEqual(["Spare", "Work", "Home"]);
  });

  it("reorders by dragging a row's handle, and a refresh mid-drag does not snap it back", async () => {
    pool = [...pool, { enabled: true, id: "3", label: "Spare" }];
    const list = await openPanel();
    layOutRows();
    const handle = within(list).getByRole("button", { name: "Move Work" });
    fireEvent.pointerDown(handle, { button: 0, clientY: 20, pointerId: 1 });
    // Past Home's middle (60): Work goes after it.
    fireEvent.pointerMove(handle, { clientY: 70, pointerId: 1 });
    expect(shown(list)).toEqual(["Home", "Work", "Spare"]);
    expect(list.querySelector("[data-dragging]")?.getAttribute("data-account-id")).toBe("1");
    await refresh();
    expect(shown(list)).toEqual(["Home", "Work", "Spare"]);
    // Past Spare's middle too.
    fireEvent.pointerMove(handle, { clientY: 110, pointerId: 1 });
    expect(shown(list)).toEqual(["Home", "Spare", "Work"]);
    expect(writes()).toEqual([]);
    fireEvent.pointerUp(handle, { pointerId: 1 });
    await waitFor(() =>
      expect(writes()).toEqual([["PUT", "/api/mimic/accounts/order", { ids: ["2", "3", "1"] }]]),
    );
    expect(list.querySelector("[data-dragging]")).toBeNull();
    await refresh();
    expect(shown(list)).toEqual(["Home", "Spare", "Work"]);
  });

  it("sends nothing for a drag dropped where it started", async () => {
    const list = await openPanel();
    layOutRows();
    const handle = within(list).getByRole("button", { name: "Move Home" });
    fireEvent.pointerDown(handle, { button: 0, clientY: 60, pointerId: 1 });
    fireEvent.pointerMove(handle, { clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(handle, { clientY: 70, pointerId: 1 });
    fireEvent.pointerUp(handle, { pointerId: 1 });
    expect(shown(list)).toEqual(["Work", "Home"]);
    expect(writes()).toEqual([]);
  });

  it("puts Mimic's order back and says why when Mimic refuses a reorder", async () => {
    refuse = "Mimic: the order must name every account once";
    const list = await openPanel();
    layOutRows();
    const release = hold();
    const handle = within(list).getByRole("button", { name: "Move Home" });
    fireEvent.pointerDown(handle, { button: 0, clientY: 60, pointerId: 1 });
    fireEvent.pointerMove(handle, { clientY: 5, pointerId: 1 });
    fireEvent.pointerUp(handle, { pointerId: 1 });
    expect(shown(list)).toEqual(["Home", "Work"]);
    release();
    expect((await screen.findByRole("alert")).textContent).toBe(refuse);
    expect(shown(list)).toEqual(["Work", "Home"]);
  });

  it("offers no handle with a single account to order", async () => {
    pool = [{ enabled: true, id: "1", label: "Work" }];
    const list = await openPanel();
    expect(within(list).queryByRole("button", { name: "Move Work" })).toBeNull();
    expect(within(list).getByRole("button", { name: "Rename Work" })).toBeTruthy();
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
    expect(within(list).queryByRole("button", { name: /^(Rename|Move) / })).toBeNull();
    expect(screen.queryByRole("button", { name: "Add account" })).toBeNull();
  });
});
