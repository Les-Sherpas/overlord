import type { UsageStatus } from "@overlord/api/client/types.gen";
import {
  zPatchApiMimicAccountsByIdBody,
  zPostApiMimicAccountsSignInFinishBody,
  zPutApiMimicAccountsOrderBody,
} from "@overlord/api/client/zod.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { usageStatusQuery } from "@overlord/api/usage/query";
import { useMimicSignIn } from "@overlord/core/usage/accounts";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useLayoutEffect } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Usage } from "./Usage";

const NOW = Date.UTC(2026, 11, 13, 12);
const PROJECT = "/test/workspace";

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
let readHeld: Promise<void> | null;
let startHeld: Promise<void> | null;
let firstRenameHeld: Promise<void> | null;
let renameReplyHeld: Promise<void> | null;
let removeHeld: Promise<void> | null;

function gate() {
  // The web tsconfig's lib predates Promise.withResolvers.
  let release: () => void = () => undefined;
  const ready = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { ready, release };
}

function hold(): () => void {
  const { ready, release } = gate();
  held = ready;
  return release;
}

function StartSignIn({ prepare }: { prepare: Parameters<typeof useMimicSignIn>[1] }) {
  const flow = useMimicSignIn(PROJECT, prepare);
  return (
    <button onClick={flow.startSignIn} type="button">
      Start sign-in
    </button>
  );
}

function NextPage({ onCommit }: { onCommit: () => void }) {
  useLayoutEffect(onCommit, [onCommit]);
  return <h1>Next page</h1>;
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
  readHeld = null;
  startHeld = null;
  firstRenameHeld = null;
  renameReplyHeld = null;
  removeHeld = null;
  calls = serve({
    "DELETE /api/mimic/accounts/:id": async ({ params }) => {
      await removeHeld;
      if (refuse === null) {
        pool = pool.filter((a) => a.id !== params.id);
      }
      return refused() ?? answerOf(pool);
    },
    "GET /api/usage/status": async () => {
      const answer = answerOf(pool);
      await readHeld;
      return answer;
    },
    "PATCH /api/mimic/accounts/:id": async ({ params, body }) => {
      await held;
      const { enabled, label } = zPatchApiMimicAccountsByIdBody.parse(body);
      if (label === "First") {
        await firstRenameHeld;
      }
      const account = pool.find((a) => a.id === params.id);
      if (refuse === null && account !== undefined) {
        account.enabled = enabled ?? account.enabled;
        account.label = label ?? account.label;
      }
      const answer = refused() ?? answerOf(pool);
      if (label !== undefined) {
        await renameReplyHeld;
      }
      return answer;
    },
    "PUT /api/mimic/accounts/order": async ({ body }) => {
      await held;
      const { ids } = zPutApiMimicAccountsOrderBody.parse(body);
      if (refuse === null) {
        if (ids.length !== pool.length || pool.some(({ id }) => !ids.includes(id))) {
          return Response.json({ error: "Expected each account once" }, { status: 400 });
        }
        pool = ids.flatMap((id) => pool.filter((a) => a.id === id));
      }
      return refused() ?? answerOf(pool);
    },
    "POST /api/mimic/accounts/sign-in": async () => {
      await startHeld;
      return refused() ?? { url: "https://claude.example/oauth/authorize?state=s1" };
    },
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
      <Usage project={PROJECT} />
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

  it("closes a pending sign-in tab without letting its late reply reopen the dialog", async () => {
    const tab = { close: vi.fn(), location: { href: "" }, opener: {} };
    vi.stubGlobal(
      "open",
      vi.fn(() => tab),
    );
    await openPanel();
    const start = gate();
    startHeld = start.ready;
    await userEvent.click(screen.getByRole("button", { name: "Add account" }));
    const dialog = await screen.findByRole("dialog", { name: "Add a Mimic account" });
    await userEvent.click(within(dialog).getByRole("button", { name: "Open the sign-in page" }));
    await waitFor(() => expect(writes()).toHaveLength(1));
    await userEvent.keyboard("{Escape}");
    await screen.findByRole("button", { name: "Add account" });

    await act(async () => start.release());
    await waitFor(() => expect(queryClient.isMutating()).toBe(0));
    expect(tab.close).toHaveBeenCalledOnce();
    expect(tab.location.href).toBe("");
    expect(screen.queryByRole("dialog", { name: "Add a Mimic account" })).toBeNull();
  });

  it("cancels the prepared sign-in target during the navigation commit", async () => {
    const user = userEvent.setup();
    const start = gate();
    startHeld = start.ready;
    const target = { cancel: vi.fn(), show: vi.fn() };
    const client = new QueryClient();

    const canceledAtCommit = vi.fn();
    const onCommit = () => {
      canceledAtCommit(target.cancel.mock.calls.length);
      start.release();
    };
    const prepare = () => target;
    const wrap = (signingIn: boolean) => (
      <QueryClientProvider client={client}>
        {signingIn ? <StartSignIn prepare={prepare} /> : <NextPage onCommit={onCommit} />}
      </QueryClientProvider>
    );
    const { rerender } = render(wrap(true));
    await user.click(screen.getByRole("button", { name: "Start sign-in" }));
    await waitFor(() => expect(writes()).toHaveLength(1));

    rerender(wrap(false));
    await waitFor(() => expect(client.isMutating()).toBe(0));
    expect(canceledAtCommit).toHaveBeenCalledExactlyOnceWith(1);
    expect(target.cancel).toHaveBeenCalledOnce();
    expect(target.show).not.toHaveBeenCalled();
    expect(screen.getByRole("heading", { name: "Next page" })).toBeTruthy();
  });

  it.each(["toggle", "rename"])(
    "keeps the %s result when an older GET answers later",
    async (operation) => {
      const list = await openPanel();
      const write = gate();
      held = write.ready;
      if (operation === "toggle") {
        await userEvent.click(within(list).getByRole("switch", { name: "Use Home" }));
      } else {
        await userEvent.click(within(list).getByRole("button", { name: "Rename Home" }));
        await userEvent.type(within(list).getByRole("textbox"), " 2{Enter}");
      }
      // A stream refresh can enter after the mutation starts but still clone the old status.
      await waitFor(() => expect(writes()).toHaveLength(1));
      const read = gate();
      readHeld = read.ready;
      const other = usageStatusQuery("/test/other");
      const refreshDone = Promise.all([
        queryClient.invalidateQueries(),
        queryClient.prefetchQuery(other),
      ]);
      await waitFor(() => expect(calls.filter(({ method }) => method === "GET")).toHaveLength(3));
      await act(async () => write.release());
      await waitFor(() => expect(queryClient.isMutating()).toBe(0));
      await act(async () => {
        read.release();
        await refreshDone;
      });
      expect(queryClient.getQueryData(usageStatusQuery(PROJECT).queryKey)).toEqual(answerOf(pool));
      expect(queryClient.getQueryData(other.queryKey)).toEqual(answerOf(pool));
      const name = operation === "toggle" ? "Use Home" : "Use Home 2";
      expect((await within(list).findByRole("switch", { name })).getAttribute("aria-checked")).toBe(
        operation === "toggle" ? "false" : "true",
      );
    },
  );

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

  it("persists successive renames in edit order if the first request takes longer", async () => {
    const list = await openPanel();
    const first = gate();
    firstRenameHeld = first.ready;
    const rename = async (from: string, to: string) => {
      await userEvent.click(within(list).getByRole("button", { name: `Rename ${from}` }));
      const field = within(list).getByRole("textbox");
      await userEvent.clear(field);
      await userEvent.type(field, `${to}{Enter}`);
    };
    await rename("Work", "First");
    await waitFor(() => expect(writes()).toHaveLength(1));
    await rename("First", "Second");
    expect(shown(list)).toEqual(["Second", "Home"]);
    await act(async () => first.release());
    await waitFor(() => expect(queryClient.isMutating()).toBe(0));

    await refresh();
    expect(shown(list)).toEqual(["Second", "Home"]);
    expect(pool.find(({ id }) => id === "1")?.label).toBe("Second");
  });

  it("does not undo a switch with an older rename snapshot", async () => {
    const list = await openPanel();
    const rename = gate();
    renameReplyHeld = rename.ready;
    await userEvent.click(within(list).getByRole("button", { name: "Rename Work" }));
    await userEvent.type(within(list).getByRole("textbox"), " 2{Enter}");
    await waitFor(() => expect(pool.find(({ id }) => id === "1")?.label).toBe("Work 2"));

    await userEvent.click(within(list).getByRole("switch", { name: "Use Home" }));
    await act(async () => rename.release());
    await waitFor(() => expect(queryClient.isMutating()).toBe(0));
    expect(queryClient.getQueryData(usageStatusQuery(PROJECT).queryKey)).toEqual(answerOf(pool));
    expect(await within(list).findByText("Off: Mimic sends it no request.")).toBeTruthy();
    expect(shown(list)).toEqual(["Work 2", "Home"]);
  });

  it("rebases an order queued behind removal onto the surviving accounts", async () => {
    pool = [...pool, { enabled: true, id: "3", label: "Spare" }];
    const list = await openPanel();
    const remove = gate();
    removeHeld = remove.ready;
    await userEvent.click(within(list).getByRole("button", { name: "Remove Spare" }));
    await userEvent.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove" }),
    );
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    within(list).getByRole("button", { name: "Move Work" }).focus();
    await userEvent.keyboard("{ArrowDown}");
    expect(shown(list)).toEqual(["Home", "Work", "Spare"]);

    await act(async () => remove.release());
    await waitFor(() => expect(queryClient.isMutating()).toBe(0));
    expect(writes()).toEqual([
      ["DELETE", "/api/mimic/accounts/3", null],
      ["PUT", "/api/mimic/accounts/order", { ids: ["2", "1"] }],
    ]);
    expect(shown(list)).toEqual(["Home", "Work"]);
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

  it("keeps live membership in the order when the pool changes during a drag", async () => {
    pool = [...pool, { enabled: true, id: "3", label: "Spare" }];
    const list = await openPanel();
    layOutRows();
    const handle = within(list).getByRole("button", { name: "Move Work" });
    fireEvent.pointerDown(handle, { button: 0, clientY: 20, pointerId: 1 });
    fireEvent.pointerMove(handle, { clientY: 70, pointerId: 1 });
    expect(shown(list)).toEqual(["Home", "Work", "Spare"]);

    pool = [...pool.filter(({ id }) => id !== "3"), { enabled: true, id: "4", label: "New" }];
    await refresh();
    await within(list).findByRole("button", { name: "Rename New" });
    expect(shown(list)).toEqual(["Home", "Work", "New"]);

    fireEvent.pointerUp(handle, { pointerId: 1 });
    await waitFor(() =>
      expect(writes()).toEqual([["PUT", "/api/mimic/accounts/order", { ids: ["2", "1", "4"] }]]),
    );
    await waitFor(() => expect(queryClient.isMutating()).toBe(0));
    expect(pool.map(({ id }) => id)).toEqual(["2", "1", "4"]);
  });

  it("abandons the drag when its account disappears and leaves the next drag usable", async () => {
    pool = [...pool, { enabled: true, id: "3", label: "Spare" }];
    const list = await openPanel();
    layOutRows();
    fireEvent.pointerDown(within(list).getByRole("button", { name: "Move Work" }), {
      button: 0,
      pointerId: 1,
    });
    fireEvent.pointerMove(list, { clientY: 70, pointerId: 1 });

    pool = pool.filter(({ id }) => id !== "1");
    await refresh();
    await waitFor(() => expect(shown(list)).toEqual(["Home", "Spare"]));
    fireEvent.pointerUp(list, { pointerId: 1 });
    expect(writes()).toEqual([]);

    fireEvent.pointerDown(within(list).getByRole("button", { name: "Move Home" }), {
      button: 0,
      pointerId: 2,
    });
    fireEvent.pointerMove(list, { clientY: 70, pointerId: 2 });
    fireEvent.pointerUp(list, { pointerId: 2 });
    await waitFor(() => expect(pool.map(({ id }) => id)).toEqual(["3", "2"]));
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
