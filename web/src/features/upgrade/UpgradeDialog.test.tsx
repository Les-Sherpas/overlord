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
  auto: false,
  check_error: null,
  checked_ts: CHECKED,
  fire_ts: null,
  host_managed: null,
  installs_now: true,
  log_tail: null,
  installed: "0.4.0",
  installed_commit: "a".repeat(40),
  installed_why: null,
  requested_by_hand_ts: null,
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
    <UpgradeDialog onOpenChange={setOpen} open={open} status={data} />
  );
}

function renderDialog(): void {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <Harness />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  status = CURRENT;
  checkAnswer = () => FOUND;
  upgradeAnswer = () => HANDED_OFF;
  calls = serve({
    "GET /api/upgrade": () => status,
    "POST /api/upgrade": (received) => upgradeAnswer(received),
    "POST /api/upgrade/check": (received) => checkAnswer(received),
  });
});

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
    expect(disabled(within(dialog).getByRole("switch", { name: "Upgrade automatically" }))).toBe(
      true,
    );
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
});

describe("where this app arms no countdown", () => {
  const APT =
    "Upgrade now installs the release on this server at once, with apt; apt also installs each new release by itself every night (unattended-upgrades).";
  const IMAGE =
    "Upgrades come from the host: this runs from a container image, so a new release is a new image.";

  it("offers Upgrade now on an apt server and says apt also upgrades it every night, without the switch", async () => {
    const user = userEvent.setup();
    status = { ...FOUND, host_managed: APT };
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    expect(dialog.textContent).toContain(APT);
    expect(within(dialog).queryByRole("switch", { name: "Upgrade automatically" })).toBeNull();
    await user.click(within(dialog).getByRole("button", { name: "Upgrade now" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(calls).toContainEqual({
      body: { target: "0.5.0" },
      method: "POST",
      path: "/api/upgrade",
      query: {},
    });
  });

  it("shows where upgrades come from instead of Upgrade now and the switch where no job installs them", async () => {
    status = { ...FOUND, host_managed: IMAGE, installs_now: false };
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    expect(
      await within(dialog).findByText("Release 0.5.0 is out; 0.4.0 is installed."),
    ).toBeTruthy();
    expect(dialog.textContent).toContain(IMAGE);
    expect(within(dialog).queryByRole("button", { name: "Upgrade now" })).toBeNull();
    expect(within(dialog).queryByRole("switch", { name: "Upgrade automatically" })).toBeNull();
    expect(within(dialog).getByRole("button", { name: "Check now" })).toBeTruthy();
  });

  it("keeps Upgrade now and the switch where this app upgrades itself", async () => {
    status = FOUND;
    renderDialog();
    const dialog = await screen.findByRole("dialog", { name: "Upgrade" });
    expect(await within(dialog).findByRole("button", { name: "Upgrade now" })).toBeTruthy();
    expect(within(dialog).getByRole("switch", { name: "Upgrade automatically" })).toBeTruthy();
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
      "an upgrade armed for the next check",
      { fire_ts: null, state: "armed", target: "0.5.0" },
      "Upgrading to 0.5.0 at the next check.",
    ],
    [
      "an upgrade armed for a time",
      { fire_ts: CHECKED + 3600, state: "armed", target: "0.5.0" },
      `Upgrading to 0.5.0 at ${clockTime((CHECKED + 3600) * 1000)}.`,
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
