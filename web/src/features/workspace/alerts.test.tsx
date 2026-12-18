import { Ctx, type PanelContext } from "@overlord/core/panel/context";
import type { Alert } from "@overlord/core/workspace/alerts";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { Alerts } from "./Alerts";

const CTX: PanelContext = {
  act: () => undefined,
  openAsk: () => undefined,
  hrefOf: () => "#",
  open: () => undefined,
  project: "/test/workspace",
  prompt: () => undefined,
  vocab: {},
};

const NOW = Date.parse("2026-12-18T12:00:00Z");

const HOST: Alert = {
  clears: "the process that raised it clears it, or at 12:05 PM",
  detail: "rss 14.2 GiB of 16 GiB",
  keys: ["host:memory-pressure:1"],
  remedy: null,
  sessions: [],
  short: "builds paused",
  since: "2026-12-18T11:48:00Z",
  tasks: {},
  what: "builds paused",
  why: "memory at 82%: the oldest build keeps running",
};

const STOPPED: Alert = {
  clears: "Fay runs again",
  detail: null,
  keys: ["pane:Fay"],
  remedy: { message: "Restart Fay.", verb: "restart Fay" },
  sessions: ["Fay"],
  short: "Fay stopped",
  since: null,
  tasks: { Fay: "Fix the login redirect" },
  what: "stopped",
  why: "its session ended",
};

/** A session the host runs with no row of the workspace: no session link (nothing lists it), no remedy. */
const GHOST: Alert = {
  clears: "overlordd stops Ghost's child",
  detail: null,
  keys: ["unrecorded:Ghost"],
  remedy: null,
  sessions: [],
  short: "Ghost has no record",
  since: null,
  tasks: {},
  what: "Ghost runs with no session record",
  why: "its sessions row was deleted, so it can do nothing: every call it makes is refused",
};

function draw(alerts: readonly Alert[]) {
  render(
    <Ctx value={CTX}>
      <Alerts alerts={alerts} main="Lead" now={NOW} readAt={NOW - 4_000} />
    </Ctx>,
  );
  return screen.getByRole("region", { name: "Alerts" });
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("Alerts", () => {
  it("names the task each session runs beside its name", () => {
    stubMatchMedia(false);
    const band = draw([STOPPED]);
    expect(within(band).getByText(/its session ended/u).textContent).toBe(
      "Fay (Fix the login redirect) stopped: its session ended",
    );
  });

  it("says what clears each alert and when its condition last held", () => {
    stubMatchMedia(false);
    const band = draw([STOPPED, HOST]);
    const [stopped, host] = within(band).getAllByRole("listitem");
    if (stopped === undefined || host === undefined) throw new Error("no alert rows");
    expect(within(stopped).getByText("clears when Fay runs again")).toBeTruthy();
    expect(within(stopped).getByText("held 4s ago")).toBeTruthy();
    expect(
      within(host).getByText("clears when the process that raised it clears it, or at 12:05 PM"),
    ).toBeTruthy();
    expect(within(host).getByText("since 12m ago · held 4s ago")).toBeTruthy();
  });

  it("draws a session with no record by its name, with no session link and no remedy", () => {
    stubMatchMedia(false);
    const band = draw([GHOST]);
    expect(within(band).getByText(/Ghost runs with no session record/u)).toBeTruthy();
    expect(within(band).queryByRole("link", { name: "Ghost" })).toBeNull();
    expect(within(band).queryByRole("button", { name: /^Ask/u })).toBeNull();
  });

  it("on a phone shows the first alert's actions on one line, what it means behind Details, and folds the rest", async () => {
    stubMatchMedia(true);
    const band = draw([HOST, STOPPED]);
    const [first] = within(band).getAllByRole("listitem");
    if (first === undefined) throw new Error("no alert row");
    expect(
      within(first)
        .getByText(/oldest build keeps running/u)
        .closest("[hidden]"),
    ).not.toBeNull();
    const details = within(first).getByRole("button", { name: "Details" });
    expect(details.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(details);
    expect(details.getAttribute("aria-expanded")).toBe("true");
    expect(
      within(first)
        .getByText(/oldest build keeps running/u)
        .closest("[hidden]"),
    ).toBeNull();
    expect(
      within(first).getByText("The model's provider keeps failing its requests, so it can't work."),
    ).toBeTruthy();
    expect(within(first).getByText("429 rate limited")).toBeTruthy();
    // The second alert stays folded behind the band's control, named on its one line.
    expect(within(band).getByRole("button", { name: "Show every alert" })).toBeTruthy();
    expect(within(band).getByText("builds paused · Fay stopped")).toBeTruthy();
  });
});
