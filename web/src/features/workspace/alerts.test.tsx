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

const STUCK: Alert = {
  detail: "429 rate limited",
  keys: ["incident:Gus:1"],
  remedy: { message: "Switch Gus.", verb: "switch Gus's model" },
  sessions: ["Gus"],
  short: "Gus stuck",
  tasks: { Gus: "Bust the asset cache" },
  what: "stuck on its model",
  why: "the model's provider keeps failing its requests, so it can't work",
};

const STOPPED: Alert = {
  detail: null,
  keys: ["pane:Fay"],
  remedy: { message: "Restart Fay.", verb: "restart Fay" },
  sessions: ["Fay"],
  short: "Fay stopped",
  tasks: {},
  what: "stopped",
  why: "its session ended",
};

/** A session the host runs with no row of the workspace: no session link (nothing lists it), no remedy. */
const GHOST: Alert = {
  detail: null,
  keys: ["unrecorded:Ghost"],
  remedy: null,
  sessions: [],
  short: "Ghost has no record",
  tasks: {},
  what: "Ghost runs with no session record",
  why: "its sessions row was deleted, so it can do nothing: every call it makes is refused",
};

function draw(alerts: readonly Alert[]) {
  render(
    <Ctx value={CTX}>
      <Alerts alerts={alerts} main="Lead" />
    </Ctx>,
  );
  return screen.getByRole("region", { name: "Alerts" });
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("Alerts", () => {
  it("names the task each session runs beside its name, and a session with none by its name alone", () => {
    stubMatchMedia(false);
    const band = draw([STUCK, STOPPED]);
    expect(within(band).getByText(/\(Bust the asset cache\) stuck on its model/u)).toBeTruthy();
    expect(within(band).getByText(/its session ended/u).textContent).toBe(
      "Fay stopped: its session ended",
    );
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
    const band = draw([STUCK, STOPPED]);
    const [first] = within(band).getAllByRole("listitem");
    if (first === undefined) throw new Error("no alert row");
    expect(
      within(first)
        .getByText(/keeps failing/u)
        .closest("[hidden]"),
    ).not.toBeNull();
    const details = within(first).getByRole("button", { name: "Details" });
    expect(details.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(details);
    expect(details.getAttribute("aria-expanded")).toBe("true");
    expect(
      within(first)
        .getByText(/keeps failing/u)
        .closest("[hidden]"),
    ).toBeNull();
    expect(
      within(first).getByText("The model's provider keeps failing its requests, so it can't work."),
    ).toBeTruthy();
    expect(within(first).getByText("429 rate limited")).toBeTruthy();
    // The second alert stays folded behind the band's control, named on its one line.
    expect(within(band).getByRole("button", { name: "Show every alert" })).toBeTruthy();
    expect(within(band).getByText("Gus stuck · Fay stopped")).toBeTruthy();
  });
});
