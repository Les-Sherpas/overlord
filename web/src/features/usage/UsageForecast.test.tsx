import { type ForecastAccount, projectForecast } from "@overlord/core/usage/forecast";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, type Mock, vi } from "vitest";
import { UsageForecast } from "./UsageForecast";

const NOW = 1_795_687_200_000;
const HOUR = 3_600_000;
/** The drawing is 456 wide: 26 of gutter, 6 on the right, so a week spans x 26..450. */
const PX_PER_HOUR = (456 - 26 - 6) / 168;
const atHour = (hours: number) => 26 + hours * PX_PER_HOUR;

function account(label: string, weight: number, resetsInHours: number | null): ForecastAccount {
  return { label, weight, resetsAt: resetsInHours === null ? null : NOW + resetsInHours * HOUR };
}

/** Pool 20% left, spent 13 h 26 m in, then refilled 90 h in. */
function week(now = NOW) {
  return projectForecast({
    accounts: [{ label: "Work", weight: 1, resetsAt: NOW + 90 * HOUR }],
    now,
    pace: 2.5,
    usedPct: 80,
  });
}

const readout = () => screen.getByTestId("usage-forecast-readout").textContent ?? "";
const slider = () => screen.getByRole("slider");
const hoverAt = (hours: number) =>
  fireEvent.pointerMove(slider(), { clientX: atHour(hours), pointerType: "mouse" });

describe("the usage forecast graphic", () => {
  let animate: Mock;
  let reduced: boolean;

  beforeEach(() => {
    reduced = false;
    animate = vi.fn(() => ({ cancel: vi.fn() }));
    Object.defineProperty(SVGElement.prototype, "animate", { configurable: true, value: animate });
    vi.stubGlobal("matchMedia", (query: string) => ({
      matches: reduced && query.includes("reduce"),
    }));
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue({
      bottom: 122,
      height: 122,
      left: 0,
      right: 456,
      top: 0,
      width: 456,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    Reflect.deleteProperty(SVGElement.prototype, "animate");
  });

  it("draws a chip over each refill and a hatched stretch for each lockout, and describes the week to a screen reader", () => {
    render(<UsageForecast forecast={week()} />);
    expect(screen.getByTestId("usage-forecast-refill").textContent).toBe("+100%");
    // Spent 13 h in, refilled at 90 h, spent again at 130 h: two stretches, the narrow one unlabelled.
    expect(screen.getAllByTestId("usage-forecast-lockout").map((l) => l.textContent)).toEqual([
      "locked 3d 4h",
      "",
    ]);
    expect(slider().getAttribute("aria-label")).toMatch(
      /^Week forecast: Pool 20% left, refills .*, lockout in 13 (h|hours)$/u,
    );
    expect(readout()).toBe("Now20% leftlockout in 13h 26m");
  });

  it("shares a chip between refills that lie close together", () => {
    const forecast = projectForecast({
      accounts: [account("A", 1, 30), account("B", 1, 31), account("C", 1, 100)],
      now: NOW,
      pace: 0,
      usedPct: 90,
    });
    render(<UsageForecast forecast={forecast} />);
    expect(screen.getAllByTestId("usage-forecast-refill").map((c) => c.textContent)).toEqual([
      "+67%",
      "+23%",
    ]);
  });

  it("draws the range to the average pace, and says which line is which", () => {
    const forecast = projectForecast({
      accounts: [account("Work", 1, 90)],
      altPace: 0.4,
      now: NOW,
      pace: 2.5,
      usedPct: 80,
    });
    render(<UsageForecast forecast={forecast} />);
    expect(screen.getByTestId("usage-forecast-band")).toBeTruthy();
    expect(screen.getByText("at the 6h pace")).toBeTruthy();
    expect(screen.getByText("at the average pace")).toBeTruthy();
  });

  it("draws no range and no legend with one pace", () => {
    render(<UsageForecast forecast={week()} />);
    expect(screen.queryByTestId("usage-forecast-band")).toBeNull();
    expect(screen.queryByText("at the 6h pace")).toBeNull();
  });

  describe("scrubbing", () => {
    it("reads the week at the pointer and goes back to now when it leaves", () => {
      render(<UsageForecast forecast={week()} />);
      hoverAt(6);
      expect(screen.getByTestId("usage-forecast-cursor")).toBeTruthy();
      expect(readout()).toMatch(/^\w{3} \d{2}:\d{2}\d+% leftlockout in /u);
      expect(slider().getAttribute("aria-valuetext")).toMatch(
        /^\w{3} \d{2}:\d{2}, \d+% left, lockout in /u,
      );
      fireEvent.pointerLeave(slider(), { pointerType: "mouse" });
      expect(screen.queryByTestId("usage-forecast-cursor")).toBeNull();
      expect(readout()).toMatch(/^Now/u);
    });

    it("snaps to a refill and names it, and to a lockout's start, which is locked", () => {
      render(<UsageForecast forecast={week()} />);
      hoverAt(89);
      expect(readout()).toMatch(/^\w{3} \d{2}:\d{2}100% leftWork refills \+100%/u);
      hoverAt(13.4);
      expect(readout()).toMatch(/0% leftlocked until /u);
      expect(screen.getByTestId("usage-forecast-readout").lastElementChild?.className).toContain(
        "text-destructive",
      );
    });

    it("tells the list which account refills under the cursor, and lets go when it moves away", () => {
      const onHot = vi.fn();
      const forecast = projectForecast({
        accounts: [{ ...account("Work", 1, 30), index: 4 }],
        now: NOW,
        pace: 0,
        usedPct: 50,
      });
      render(<UsageForecast forecast={forecast} onHot={onHot} />);
      expect(onHot).toHaveBeenLastCalledWith([]);
      hoverAt(30);
      expect(onHot).toHaveBeenLastCalledWith([4]);
      hoverAt(60);
      expect(onHot).toHaveBeenLastCalledWith([]);
    });

    it("lights the refills of the account the list hovers and dims the rest", () => {
      const forecast = projectForecast({
        accounts: [account("A", 1, 28), { ...account("B", 1, 100), index: 1 }],
        now: NOW,
        pace: 0,
        usedPct: 50,
      });
      const { rerender } = render(<UsageForecast forecast={forecast} hot={null} />);
      for (const chip of screen.getAllByTestId("usage-forecast-refill")) {
        expect(chip.getAttribute("class")).not.toContain("opacity-35");
      }
      rerender(<UsageForecast forecast={forecast} hot={1} />);
      const [first, second] = screen.getAllByTestId("usage-forecast-refill");
      expect(first?.getAttribute("class")).toContain("opacity-35");
      expect(second?.getAttribute("class")).toContain("text-foreground");
    });

    it("holds the cursor on a click, and lets it go on the next", () => {
      render(<UsageForecast forecast={week()} />);
      const click = () => {
        fireEvent.pointerDown(slider(), {
          clientX: atHour(89),
          pointerId: 1,
          pointerType: "mouse",
        });
        fireEvent.pointerUp(slider(), { clientX: atHour(89), pointerId: 1, pointerType: "mouse" });
      };
      click();
      fireEvent.pointerLeave(slider(), { pointerType: "mouse" });
      expect(readout()).toContain("Work refills");
      // A held cursor does not follow the pointer.
      hoverAt(20);
      expect(readout()).toContain("Work refills");
      click();
      hoverAt(20);
      expect(readout()).not.toContain("Work refills");
      fireEvent.pointerLeave(slider(), { pointerType: "mouse" });
      expect(readout()).toMatch(/^Now/u);
    });

    it("follows a finger dragged along the chart and keeps the reading when it lifts", () => {
      render(<UsageForecast forecast={week()} />);
      fireEvent.pointerDown(slider(), { clientX: atHour(10), pointerId: 2, pointerType: "touch" });
      fireEvent.pointerMove(slider(), { clientX: atHour(89), pointerId: 2, pointerType: "touch" });
      fireEvent.pointerUp(slider(), { clientX: atHour(89), pointerId: 2, pointerType: "touch" });
      fireEvent.pointerLeave(slider(), { pointerType: "touch" });
      expect(readout()).toContain("Work refills");
    });

    it("lets a finger that is not on the chart move nothing", () => {
      render(<UsageForecast forecast={week()} />);
      fireEvent.pointerMove(slider(), { clientX: atHour(50), pointerId: 3, pointerType: "touch" });
      expect(screen.queryByTestId("usage-forecast-cursor")).toBeNull();
    });
  });

  describe("from the keyboard", () => {
    it("steps by the hour, by six with Shift and by the day, and holds there", () => {
      render(<UsageForecast forecast={week()} />);
      fireEvent.keyDown(slider(), { key: "ArrowRight" });
      const hour = slider().getAttribute("aria-valuenow");
      fireEvent.keyDown(slider(), { key: "ArrowRight", shiftKey: true });
      expect(Number(slider().getAttribute("aria-valuenow")) - Number(hour)).toBe(6 * HOUR);
      fireEvent.keyDown(slider(), { key: "PageUp" });
      expect(Number(slider().getAttribute("aria-valuenow")) - Number(hour)).toBe(30 * HOUR);
      fireEvent.keyDown(slider(), { key: "PageDown" });
      fireEvent.keyDown(slider(), { key: "ArrowLeft" });
      expect(Number(slider().getAttribute("aria-valuenow")) - Number(hour)).toBe(5 * HOUR);
    });

    it("hops to the next and the previous refill or lockout with ] and [", () => {
      render(<UsageForecast forecast={week()} />);
      fireEvent.keyDown(slider(), { key: "]" });
      expect(readout()).toContain("locked until");
      fireEvent.keyDown(slider(), { key: "]" });
      expect(readout()).toContain("Work refills +100%");
      fireEvent.keyDown(slider(), { key: "[" });
      expect(readout()).toContain("locked until");
    });

    it("goes to the end of the week with End and back to now with Home", () => {
      render(<UsageForecast forecast={week()} />);
      fireEvent.keyDown(slider(), { key: "End" });
      expect(slider().getAttribute("aria-valuenow")).toBe(String(NOW + 168 * HOUR));
      fireEvent.keyDown(slider(), { key: "Home" });
      expect(readout()).toMatch(/^Now/u);
    });

    it("lets the cursor go on the first Escape and the popover close on the second", () => {
      const outer = vi.fn();
      render(
        // biome-ignore lint/a11y/noStaticElementInteractions: stands for the popover that closes on Escape.
        <div onKeyDown={outer}>
          <UsageForecast forecast={week()} />
        </div>,
      );
      fireEvent.keyDown(slider(), { key: "ArrowRight" });
      expect(outer).toHaveBeenCalledTimes(1);
      fireEvent.keyDown(slider(), { key: "Escape" });
      expect(outer).toHaveBeenCalledTimes(1);
      expect(readout()).toMatch(/^Now/u);
      fireEvent.keyDown(slider(), { key: "Escape" });
      expect(outer).toHaveBeenCalledTimes(2);
    });

    it("leaves other keys alone, and lets the cursor go when focus leaves", () => {
      render(<UsageForecast forecast={week()} />);
      const tab = fireEvent.keyDown(slider(), { key: "Tab" });
      expect(tab).toBe(true);
      fireEvent.keyDown(slider(), { key: "ArrowRight" });
      expect(screen.getByTestId("usage-forecast-cursor")).toBeTruthy();
      act(() => slider().focus());
      act(() => slider().blur());
      expect(screen.queryByTestId("usage-forecast-cursor")).toBeNull();
    });
  });

  it("keeps the cursor on its instant while the clock ticks on", () => {
    const { rerender } = render(<UsageForecast forecast={week()} />);
    fireEvent.keyDown(slider(), { key: "]" });
    fireEvent.keyDown(slider(), { key: "]" });
    expect(readout()).toContain("Work refills");
    rerender(<UsageForecast forecast={week(NOW + 15_000)} />);
    expect(readout()).toContain("Work refills");
  });

  it("slides the plot in once when it opens, not at each update", () => {
    const { rerender } = render(<UsageForecast forecast={week()} />);
    expect(animate).toHaveBeenCalledTimes(1);
    const [frames] = animate.mock.calls[0] ?? [];
    expect(frames.map((f: { transform: string }) => f.transform)).toEqual([
      "translateX(-22px)",
      "translateX(0)",
    ]);
    const plot = screen.getAllByTestId("usage-forecast-lockout")[0]?.parentElement;
    rerender(<UsageForecast forecast={week(NOW + 15_000)} />);
    expect(animate).toHaveBeenCalledTimes(1);
    expect(screen.getAllByTestId("usage-forecast-lockout")[0]?.parentElement).toBe(plot);
  });

  it("draws in place under reduced motion", () => {
    reduced = true;
    render(<UsageForecast forecast={week()} />);
    expect(animate).not.toHaveBeenCalled();
  });

  it("draws nothing for a week it cannot say anything about, as Mimic draws nothing", () => {
    const flat = projectForecast({ accounts: [], now: NOW, pace: null, usedPct: 40 });
    const { container } = render(<UsageForecast forecast={flat} />);
    expect(container.firstChild).toBeNull();
  });

  it("says so when Mimic reports no usage", () => {
    render(<UsageForecast forecast={null} />);
    expect(screen.getByTestId("usage-forecast-empty").textContent).toMatch(/No forecast yet/u);
    expect(animate).not.toHaveBeenCalled();
  });
});
