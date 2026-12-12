import { RAIL_WIDTH_KEY } from "@overlord/core/shell/railWidth";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { Sidebar, SidebarProvider, SidebarRail } from "./sidebar";

function renderRail() {
  render(
    <SidebarProvider>
      <Sidebar collapsible="icon">
        <SidebarRail />
      </Sidebar>
    </SidebarProvider>,
  );
  const wrapper = document.querySelector<HTMLElement>('[data-slot="sidebar-wrapper"]');
  if (wrapper === null) throw new Error("no sidebar wrapper");
  return {
    drawn: () => wrapper.style.getPropertyValue("--sidebar-width"),
    state: () => document.querySelector('[data-slot="sidebar"]')?.getAttribute("data-state"),
  };
}

const edge = () => screen.getByRole("separator", { name: "Resize the sidebar" });
const stored = () => JSON.parse(localStorage.getItem(RAIL_WIDTH_KEY) ?? "null");

describe("the rail's edge", () => {
  beforeEach(() => {
    localStorage.clear();
    document.cookie = "sidebar_state=; max-age=0; path=/";
    stubMatchMedia(false);
    // jsdom captures no pointer.
    Element.prototype.setPointerCapture = () => undefined;
    Element.prototype.hasPointerCapture = () => true;
  });
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it("draws the 16rem width until one is dragged", () => {
    const rail = renderRail();
    expect(rail.drawn()).toBe("256px");
    expect(edge().getAttribute("aria-valuenow")).toBe("256");
  });

  it("follows a drag live and keeps the width only once the pointer lets go", () => {
    const rail = renderRail();
    fireEvent.pointerDown(edge(), { button: 0, clientX: 256 });
    fireEvent.pointerMove(edge(), { clientX: 316 });
    expect(rail.drawn()).toBe("316px");
    expect(stored()).toBeNull();
    fireEvent.lostPointerCapture(edge());
    expect(stored()).toEqual({ rail: 316 });
    fireEvent.pointerMove(edge(), { clientX: 400 });
    expect(rail.drawn()).toBe("316px");
  });

  it("holds a drag between the minimum and the maximum width", () => {
    const rail = renderRail();
    fireEvent.pointerDown(edge(), { button: 0, clientX: 256 });
    fireEvent.pointerMove(edge(), { clientX: 10 });
    expect(rail.drawn()).toBe("200px");
    fireEvent.pointerMove(edge(), { clientX: 2000 });
    expect(rail.drawn()).toBe("480px");
  });

  it("does not fold the rail when a drag ends, but folds it on a plain click", () => {
    const rail = renderRail();
    fireEvent.pointerDown(edge(), { button: 0, clientX: 256 });
    fireEvent.pointerMove(edge(), { clientX: 300 });
    fireEvent.lostPointerCapture(edge());
    fireEvent.click(edge());
    expect(rail.state()).toBe("expanded");
    fireEvent.pointerDown(edge(), { button: 0, clientX: 300 });
    fireEvent.pointerMove(edge(), { clientX: 301 });
    fireEvent.lostPointerCapture(edge());
    fireEvent.click(edge());
    expect(rail.state()).toBe("collapsed");
  });

  it("is resized by the arrow keys, Home and End while focused", async () => {
    const rail = renderRail();
    edge().focus();
    await userEvent.keyboard("{ArrowRight}");
    expect(rail.drawn()).toBe("272px");
    expect(stored()).toEqual({ rail: 272 });
    await userEvent.keyboard("{Home}");
    expect(rail.drawn()).toBe("200px");
    await userEvent.keyboard("{End}");
    expect(rail.drawn()).toBe("480px");
  });

  it("draws the width remembered from a last visit, held to the bounds", () => {
    localStorage.setItem(RAIL_WIDTH_KEY, JSON.stringify({ rail: 9999 }));
    expect(renderRail().drawn()).toBe("480px");
  });

  it("is only the fold button on a phone", () => {
    stubMatchMedia(true);
    renderRail();
    expect(screen.queryByRole("separator")).toBeNull();
  });
});
