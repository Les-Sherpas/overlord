import type { BrowserState, BrowserTab } from "@overlord/api/browser/browser";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { BrowserPage } from "./BrowserPage";

const tab = (id: string, owner: string | null, title: string, held = false): BrowserTab => ({
  held,
  id,
  owner,
  title,
  url: `https://example.test/${id}`,
});

const STATE: BrowserState = {
  enabled: true,
  tabs: [
    tab("1", null, "Mine"),
    tab("2", "Zed", "Z page", true),
    tab("3", "Ann", "A page"),
    tab("4", "Zed", ""),
  ],
  up: true,
};

function show(state: BrowserState, session: string | null = null) {
  const onOpen = vi.fn();
  const onClose = vi.fn();
  const onShowAll = vi.fn();
  render(
    <SidebarProvider>
      <BrowserPage
        onClose={onClose}
        onOpen={onOpen}
        onShowAll={onShowAll}
        session={session}
        state={state}
      />
    </SidebarProvider>,
  );
  return { onClose, onOpen, onShowAll };
}

describe("the Browser page", () => {
  it("lists the tabs under the session that drives each, the user's own last, and marks the held one", () => {
    show(STATE);
    const names = screen.getAllByRole("region").map((r) => r.getAttribute("aria-label"));
    expect(names).toEqual(["Driven by Ann", "Driven by Zed", "Opened by you"]);
    const zed = screen.getByRole("region", { name: "Driven by Zed" });
    expect(
      within(zed)
        .getAllByRole("button")
        .map((b) => b.textContent)
        .filter((text) => text !== ""),
    ).toEqual(["Z pagehttps://example.test/2Held by you", "Untitled tabhttps://example.test/4"]);
  });

  it("closes any tab from its row, whoever drives it, without opening it", async () => {
    const { onClose, onOpen } = show(STATE);
    await userEvent.click(screen.getByRole("button", { name: "Close A page" }));
    await userEvent.click(screen.getByRole("button", { name: "Close untitled tab" }));
    expect(onClose.mock.calls.map(([closed]) => closed.id)).toEqual(["3", "4"]);
    expect(onOpen).not.toHaveBeenCalled();
  });

  it("opens the tab clicked with its id and title", async () => {
    const { onOpen } = show(STATE);
    await userEvent.click(screen.getByRole("button", { name: /^A page/u }));
    expect(onOpen).toHaveBeenCalledWith(tab("3", "Ann", "A page"));
  });

  it("says the host setting that turns the browser on when none is configured", () => {
    show({ enabled: false, tabs: [], up: false });
    expect(screen.getByText("No server browser")).toBeTruthy();
    expect(screen.getByText("browser.socket")).toBeTruthy();
  });

  it("says the host does not answer, ahead of an empty list", () => {
    show({ enabled: true, tabs: [], up: false });
    expect(screen.getByText("The browser is not answering")).toBeTruthy();
    expect(screen.queryByText("No tabs open")).toBeNull();
  });

  it("says no tab is open when the host answers with none", () => {
    show({ enabled: true, tabs: [], up: true });
    expect(screen.getByText("No tabs open")).toBeTruthy();
  });

  it("narrows to one session's tabs and lets the reader drop the narrowing", async () => {
    const { onShowAll } = show(STATE, "Zed");
    expect(screen.getAllByRole("region").map((r) => r.getAttribute("aria-label"))).toEqual([
      "Driven by Zed",
    ]);
    await userEvent.click(screen.getByRole("button", { name: "Show every tab" }));
    expect(onShowAll).toHaveBeenCalledOnce();
  });

  it("says a session has no tab open, and offers every tab", async () => {
    const { onShowAll } = show(STATE, "Nobody");
    expect(screen.getByText("No tabs for Nobody")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Show every tab" }));
    expect(onShowAll).toHaveBeenCalledOnce();
  });
});
