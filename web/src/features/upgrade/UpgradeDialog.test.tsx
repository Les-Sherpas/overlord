import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import { type Call, type Handler, serve } from "@overlord/api/testing/fakeOverlordd";
import { upgradeQuery } from "@overlord/api/upgrade/query";
import { clockTime } from "@overlord/core/time";
import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, describe, expect, it } from "vitest";
import { UpgradeDialog } from "./UpgradeDialog";

const CHECKED = 1_800_000_000;
const CURRENT: UpgradeStatus = {
  check_error: null,
  checked_ts: CHECKED,
  host_says: "Upgrade now installs the release on this server at once, with apt.",
  installs_now: true,
  log_tail: null,
  installed: "0.4.0",
  installed_commit: "a".repeat(40),
  installed_why: null,
  last_requested_ts: null,
  latest: "0.4.0",
  notes_url: "https://github.com/Les-Sherpas/overlord/releases/tag/v0.4.0",
  outcome: null,
  workspace: "/perso/workspace",
  requested_ts: null,
  state: "current",
  target: null,
};
/** What a check run a minute later finds: 0.5.0 is out. */
const FOUND: UpgradeStatus = {
  ...CURRENT,
  checked_ts: CHECKED + 60,
  latest: "0.5.0",
  notes_url: "https://github.com/Les-Sherpas/overlord/releases/tag/v0.5.0",
  state: "available",
  target: "0.5.0",
};

let status: UpgradeStatus = CURRENT;
let calls: Call[] = [];
let statusAnswer: Handler = () => status;
let checkAnswer: Handler = () => FOUND;
/** What overlordd answers a taken upgrade. */
const HANDED_OFF = {
  action: "handed-off",
  installed: "0.4.0",
  log: "/w/.overlord/upgrade.log",
  notes_url: null,
  row: 1,
  target: "0.5.0",
};
let upgradeAnswer: Handler = () => HANDED_OFF;

/** Whether a control refuses input: the native attribute or base-ui's `aria-disabled`. */
function disabled(control: HTMLElement): boolean {
  return control.hasAttribute("disabled") || control.getAttribute("aria-disabled") === "true";
}
/** The dialog over the upgrade query, opened, as the footer holds it. */
function Harness() {
  const [open, setOpen] = useState(true);
  const { data } = useQuery(upgradeQuery);
  return data === undefined ? null : (
    <>
      <button onClick={() => setOpen(true)} type="button">
        Open upgrade
      </button>
      <UpgradeDialog onOpenChange={setOpen} open={open} status={data} />
    </>
  );
}

function renderDialog(): QueryClient {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <Harness />
    </QueryClientProvider>,
  );
  return queryClient;
}

beforeEach(() => {
  status = CURRENT;
  statusAnswer = () => status;
  checkAnswer = () => FOUND;
  upgradeAnswer = () => HANDED_OFF;
  calls = serve({
    "GET /api/upgrade": (received) => statusAnswer(received),
    "POST /api/upgrade": (received) => upgradeAnswer(received),
    "POST /api/upgrade/check": (received) => checkAnswer(received),
  });
});

function holdAnswer() {
  // The test lib predates Promise.withResolvers.
  let answer: (response: Response) => void = () => undefined;
  const pending = new Promise<Response>((resolve) => {
    answer = resolve;
  });
  return { answer, pending };
}

describe("Check now", () => {
  it("asks GitHub, is busy meanwhile, then shows the release it found and installs nothing", async () => {
    const user = userEvent.setup();
    let resolve: (value: UpgradeStatus) => void = () => undefined;
    const promise = new Promise<UpgradeStatus>((done) => {
      resolve = done;
    });
    checkAnswer = () => promise;
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    expect(within(dialog).getByText("0.4.0 is the latest release.")).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Check now" }));
    const checking = await within(dialog).findByRole("button", { name: "Checking…" });
    expect(disabled(checking)).toBe(true);
    resolve(FOUND);
    expect(
      await within(dialog).findByText("Release 0.5.0 is out; 0.4.0 is installed."),
    ).toBeTruthy();
    expect(within(dialog).getByRole("link", { name: "Release notes for 0.5.0" })).toBeTruthy();
    expect(
      within(dialog).getByText(
        new RegExp(`^Releases checked at ${clockTime((CHECKED + 60) * 1000)}\\.`, "u"),
      ),
    ).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Check now" })).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Upgrade now" })).toBeTruthy();
    expect(calls.filter((c) => c.method === "POST").map((c) => c.path)).toEqual([
      "/api/upgrade/check",
    ]);
  });

  it("keeps the check result when an older status read answers later", async () => {
    const user = userEvent.setup();
    const queryClient = renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    const check = holdAnswer();
    const stale = holdAnswer();
    const other = holdAnswer();
    checkAnswer = () => check.pending;

    await user.click(within(dialog).getByRole("button", { name: "Check now" }));
    await within(dialog).findByRole("button", { name: "Checking…" });
    statusAnswer = () => stale.pending;
    const refreshing = queryClient.refetchQueries({ exact: true, queryKey: upgradeQuery.queryKey });
    const unrelated = queryClient
      .fetchQuery({
        queryFn: () => other.pending,
        queryKey: [...upgradeQuery.queryKey, "unrelated"],
      })
      .catch((error: unknown) => error);
    try {
      await waitFor(() => expect(calls.filter((call) => call.method === "GET")).toHaveLength(2));
      check.answer(Response.json(FOUND));
      await within(dialog).findByText("Release 0.5.0 is out; 0.4.0 is installed.");

      stale.answer(Response.json(CURRENT));
      await refreshing;
      expect(queryClient.getQueryData(upgradeQuery.queryKey)).toEqual(FOUND);
    } finally {
      check.answer(Response.json(FOUND));
      stale.answer(Response.json(CURRENT));
      other.answer(Response.json(null));
      await Promise.allSettled([refreshing, unrelated]);
    }
    await expect(unrelated).resolves.toBeInstanceOf(Response);
  });

  it("shows why a check failed", async () => {
    const user = userEvent.setup();
    checkAnswer = () => ({
      ...CURRENT,
      check_error: "gh could not read Les-Sherpas/overlord (t: HTTP 503)",
      checked_ts: CHECKED + 60,
    });
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    await user.click(within(dialog).getByRole("button", { name: "Check now" }));
    expect(
      await within(dialog).findByText(
        new RegExp(
          `^Releases checked at ${clockTime((CHECKED + 60) * 1000)}, which failed: gh could not read Les-Sherpas/overlord \\(t: HTTP 503\\)\\.`,
          "u",
        ),
      ),
    ).toBeTruthy();
  });

  it("shows overlordd's refusal", async () => {
    const user = userEvent.setup();
    checkAnswer = () =>
      Response.json({ error: "only the user's session asks GitHub" }, { status: 409 });
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    await user.click(within(dialog).getByRole("button", { name: "Check now" }));
    expect((await within(dialog).findByRole("alert")).textContent).toBe(
      "only the user's session asks GitHub",
    );
  });

  it("is disabled while an upgrade runs", async () => {
    status = { ...FOUND, requested_ts: CHECKED, state: "running" };
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    // Nothing to check for while an upgrade restarts the app.
    expect(disabled(within(dialog).getByRole("button", { name: "Check now" }))).toBe(true);
  });
});

describe("Upgrade now", () => {
  it("closes the dialog once overlordd takes the upgrade", async () => {
    const user = userEvent.setup();
    status = FOUND;
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    await user.click(within(dialog).getByRole("button", { name: "Upgrade now" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(calls).toContainEqual({
      body: { target: "0.5.0" },
      method: "POST",
      path: "/api/upgrade",
      query: {},
    });
  });

  it("stays open with the refusal when overlordd refuses it", async () => {
    const user = userEvent.setup();
    status = FOUND;
    upgradeAnswer = () =>
      Response.json(
        { error: "the upgrade target moved to 0.5.1 since this page read it" },
        { status: 409 },
      );
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    await user.click(within(dialog).getByRole("button", { name: "Upgrade now" }));
    expect((await within(dialog).findByRole("alert")).textContent).toBe(
      "the upgrade target moved to 0.5.1 since this page read it",
    );
    expect(screen.getByRole("dialog", { name: "Upgrade" })).toBeTruthy();
  });

  it.each([true, false])(
    "shows the handoff or refusal before the status refresh finishes (succeeds=%s)",
    async (succeeds) => {
      const user = userEvent.setup();
      status = FOUND;
      upgradeAnswer = () =>
        succeeds ? HANDED_OFF : Response.json({ error: "upgrade refused" }, { status: 409 });
      renderDialog();
      const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
      const refresh = holdAnswer();
      statusAnswer = () => refresh.pending;
      await user.click(within(dialog).getByRole("button", { name: "Upgrade now" }));

      try {
        if (succeeds) {
          await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        } else {
          expect((await within(dialog).findByRole("alert")).textContent).toBe("upgrade refused");
          expect(disabled(within(dialog).getByRole("button", { name: "Upgrade now" }))).toBe(false);
        }
        await waitFor(() =>
          expect(
            calls.filter((call) => call.method === "GET" && call.path === "/api/upgrade"),
          ).toHaveLength(2),
        );
      } finally {
        refresh.answer(Response.json(FOUND));
      }
    },
  );
});

describe("reopening during an action", () => {
  it.each([
    { action: "Check now", succeeds: false },
    { action: "Check now", succeeds: true },
    { action: "Upgrade now", succeeds: false },
    { action: "Upgrade now", succeeds: true },
  ])("ignores stale $action feedback when succeeds=$succeeds", async ({ action, succeeds }) => {
    const user = userEvent.setup();
    const checking = action === "Check now";
    const path = checking ? "/api/upgrade/check" : "/api/upgrade";
    status = checking ? CURRENT : FOUND;
    const { answer, pending } = holdAnswer();
    if (checking) {
      checkAnswer = () => pending;
    } else {
      upgradeAnswer = () => pending;
    }
    const queryClient = renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    await user.click(within(dialog).getByRole("button", { name: action }));
    await waitFor(() =>
      expect(calls).toContainEqual(expect.objectContaining({ method: "POST", path })),
    );
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await user.click(await screen.findByRole("button", { name: "Open upgrade" }));
    const reopened = await screen.findByRole("dialog", { name: "Upgrade" });
    expect(disabled(within(reopened).getByRole("button", { name: action }))).toBe(false);

    answer(
      succeeds
        ? Response.json(checking ? FOUND : HANDED_OFF)
        : Response.json({ error: "refused before reopening" }, { status: 409 }),
    );

    await waitFor(() => expect(queryClient.isMutating()).toBe(0));
    expect(screen.getByRole("dialog", { name: "Upgrade" })).toBe(reopened);
    expect(within(reopened).queryByRole("alert")).toBeNull();
    expect(disabled(within(reopened).getByRole("button", { name: action }))).toBe(false);
    if (checking && succeeds) {
      expect(await within(reopened).findByRole("button", { name: "Upgrade now" })).toBeTruthy();
    }
    expect(calls.filter((call) => call.method === "POST").map((call) => call.path)).toEqual([path]);
  });

  it("keeps a newer refusal visible when an older upgrade is accepted", async () => {
    const user = userEvent.setup();
    status = FOUND;
    const older = holdAnswer();
    upgradeAnswer = () => older.pending;
    const queryClient = renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    await user.click(within(dialog).getByRole("button", { name: "Upgrade now" }));
    await waitFor(() =>
      expect(calls).toContainEqual(
        expect.objectContaining({ method: "POST", path: "/api/upgrade" }),
      ),
    );
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await user.click(await screen.findByRole("button", { name: "Open upgrade" }));
    const reopened = await screen.findByRole("dialog", { name: "Upgrade" });
    upgradeAnswer = () => Response.json({ error: "newer refusal" }, { status: 409 });
    await user.click(within(reopened).getByRole("button", { name: "Upgrade now" }));
    expect((await within(reopened).findByRole("alert")).textContent).toBe("newer refusal");
    older.answer(Response.json(HANDED_OFF));
    await waitFor(() => expect(queryClient.isMutating()).toBe(0));
    expect(within(reopened).getByRole("alert").textContent).toBe("newer refusal");
    expect(calls.filter((call) => call.method === "POST").map((call) => call.path)).toEqual([
      "/api/upgrade",
      "/api/upgrade",
    ]);
  });
});

describe("where upgrades come from", () => {
  const APT =
    "Upgrade now installs the release on this server at once, with apt; apt also installs each new release by itself every night (unattended-upgrades).";
  const IMAGE =
    "Upgrades come from the host: this runs from a container image, so a new release is a new image.";

  it("offers Upgrade now on an apt server and says apt also upgrades it every night", async () => {
    const user = userEvent.setup();
    status = { ...FOUND, host_says: APT };
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    expect(dialog.textContent).toContain(APT);
    await user.click(within(dialog).getByRole("button", { name: "Upgrade now" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(calls).toContainEqual({
      body: { target: "0.5.0" },
      method: "POST",
      path: "/api/upgrade",
      query: {},
    });
  });

  it("shows where upgrades come from instead of Upgrade now where no job installs them", async () => {
    status = { ...FOUND, host_says: IMAGE, installs_now: false };
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    expect(
      await within(dialog).findByText("Release 0.5.0 is out; 0.4.0 is installed."),
    ).toBeTruthy();
    expect(dialog.textContent).toContain(IMAGE);
    expect(within(dialog).queryByRole("button", { name: "Upgrade now" })).toBeNull();
    expect(within(dialog).getByRole("button", { name: "Check now" })).toBeTruthy();
  });
});

describe("the upgrade job's log", () => {
  it("shows a failed upgrade's log end verbatim, with the retry", async () => {
    const tail =
      "overlord-upgrade: apt-get install overlord=0.5.0\nE: Version '0.5.0' for 'overlord' was not found";
    status = { ...FOUND, log_tail: tail, outcome: "failed: exit 100", state: "failed" };
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    expect(
      within(dialog).getByText(
        "The upgrade to 0.5.0 failed (exit 100). Upgrade now tries it again.",
      ),
    ).toBeTruthy();
    expect(within(dialog).getByLabelText("Upgrade log").textContent).toBe(tail);
    expect(within(dialog).getByRole("button", { name: "Upgrade now" })).toBeTruthy();
  });

  it("shows nothing when the status carries no log", async () => {
    status = FOUND;
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    expect(await within(dialog).findByRole("button", { name: "Upgrade now" })).toBeTruthy();
    expect(within(dialog).queryByLabelText("Upgrade log")).toBeNull();
  });
});

describe("the state's sentence", () => {
  it.each<[string, Partial<UpgradeStatus>, string]>([
    [
      "a failed upgrade, without the outcome's prefix",
      { outcome: "failed: exit 1", state: "failed", target: "0.5.0" },
      "The upgrade to 0.5.0 failed (exit 1). Upgrade now tries it again.",
    ],
    [
      "an install with no release version, and why",
      { installed: null, installed_why: "dev build", state: "unknown" },
      "This install names no release version (dev build).",
    ],
    [
      "an install with no release version",
      { installed: null, installed_why: null, state: "unknown" },
      "This install names no release version.",
    ],
    [
      "an install no release check has answered for",
      { installed: "0.4.0", state: "unknown" },
      "0.4.0 is installed; no release check has answered yet.",
    ],
  ])("says %s", async (_, patch, sentence) => {
    status = { ...CURRENT, ...patch };
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    expect(within(dialog).getByText(sentence)).toBeTruthy();
  });
});
