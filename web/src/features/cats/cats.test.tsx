import { act, render, renderHook, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { CatFloor, CatFloorClaim, CatStripGate } from "./CatStripGate";
import { CatsSection } from "./CatsSection";
import {
  catsOn,
  catsRoster,
  resetCatsRoster,
  setCats,
  setCatsRoster,
  useCats,
  useCatsRoster,
} from "./store";

vi.mock("@spare-cycles/cats/react", () => ({
  default: ({ assets, cats }: { assets: string; cats?: readonly { name: string }[] }) => (
    <div
      data-assets={assets}
      data-names={cats?.map((cat) => cat.name).join(",")}
      data-testid="cat-strip"
    />
  ),
}));

const DEFAULT_NAMES = ["Biscuit", "Pepper", "Shadow", "Butter"];

beforeEach(() => window.localStorage.clear());

describe("the cats' store", () => {
  it("is off until turned on, and forgets the switch when turned off", () => {
    const { result } = renderHook(() => useCats());
    expect(result.current).toBe(false);
    act(() => setCats(true));
    expect(result.current).toBe(true);
    expect(catsOn()).toBe(true);
    act(() => setCats(false));
    expect(result.current).toBe(false);
    expect(window.localStorage.getItem("overlord-cats")).toBeNull();
  });

  it("reads the four defaults when the stored roster is missing, not JSON, or invalid", () => {
    expect(catsRoster().map((cat) => cat.name)).toEqual(DEFAULT_NAMES);
    for (const stored of [
      "{oops",
      "[]",
      JSON.stringify([{ color: "blue", id: "a", name: "Tom" }]),
    ]) {
      window.localStorage.setItem("overlord-cats-roster", stored);
      expect(catsRoster().map((cat) => cat.name)).toEqual(DEFAULT_NAMES);
    }
  });

  it("tells its readers when the roster changes, and forgets it on reset", () => {
    const { result } = renderHook(() => useCatsRoster());
    act(() => setCatsRoster([{ color: "#3366cc", id: "a", name: "Tom" }]));
    expect(result.current.map((cat) => cat.name)).toEqual(["Tom"]);
    act(() => resetCatsRoster());
    expect(result.current.map((cat) => cat.name)).toEqual(DEFAULT_NAMES);
    expect(window.localStorage.getItem("overlord-cats-roster")).toBeNull();
  });
});

describe("CatStripGate", () => {
  it("draws no cats until turned on, then the roster's, and removes them when turned off", async () => {
    render(<CatStripGate />);
    expect(screen.queryByTestId("cat-strip")).toBeNull();
    act(() => setCats(true));
    const strip = await screen.findByTestId("cat-strip");
    expect(strip.dataset.assets).toBe("/cats");
    expect(strip.dataset.names).toBe(DEFAULT_NAMES.join(","));
    act(() => setCatsRoster([{ color: "#3366cc", id: "a", name: "Tom" }]));
    expect(screen.getByTestId("cat-strip").dataset.names).toBe("Tom");
    act(() => setCats(false));
    expect(screen.queryByTestId("cat-strip")).toBeNull();
  });

  it("walks the whole viewport on its anchor's top edge, out of any pane, and follows it when the viewport resizes", async () => {
    let anchorTop = 600;
    const rect = vi
      .spyOn(HTMLElement.prototype, "getBoundingClientRect")
      .mockImplementation(() => new DOMRect(0, anchorTop, 0, 0));
    act(() => setCats(true));
    render(
      <div className="overflow-hidden">
        <CatStripGate />
      </div>,
    );
    const box = (await screen.findByTestId("cat-strip")).parentElement;
    expect(box?.parentElement).toBe(document.body);
    expect(box?.className).toContain("inset-x-0");
    expect(box?.style.top).toBe("600px");
    anchorTop = 420;
    act(() => window.dispatchEvent(new Event("resize")));
    expect(box?.style.top).toBe("420px");
    rect.mockRestore();
  });
});

describe("CatFloor", () => {
  it("claims the floor while mounted, so the shell's strip stands down, and gives it back", () => {
    const claim = vi.fn();
    const { unmount } = render(
      <CatFloorClaim value={claim}>
        <CatFloor />
      </CatFloorClaim>,
    );
    expect(claim.mock.calls).toEqual([[true]]);
    unmount();
    expect(claim.mock.calls).toEqual([[true], [false]]);
  });
});

describe("CatsSection", () => {
  it("turns the cats on in this browser", async () => {
    const user = userEvent.setup();
    render(<CatsSection />);
    const cats = screen.getByRole("switch", { name: "Cats along the bottom" });
    expect(cats.getAttribute("aria-checked")).toBe("false");
    await user.click(cats);
    expect(window.localStorage.getItem("overlord-cats")).toBe("on");
    expect(cats.getAttribute("aria-checked")).toBe("true");
  });

  it("edits the roster: add, rename, remove down to one, reset to the four", async () => {
    const user = userEvent.setup();
    render(<CatsSection />);
    const list = screen.getByRole("list", { name: "Cats" });
    const stored = (): { name: string }[] =>
      JSON.parse(window.localStorage.getItem("overlord-cats-roster") ?? "[]");
    expect(within(list).getAllByRole("listitem")).toHaveLength(4);

    await user.click(screen.getByRole("button", { name: "Add cat" }));
    expect(within(list).getAllByRole("listitem")).toHaveLength(5);
    expect(stored()).toHaveLength(5);
    expect(screen.getByDisplayValue("Cat 5").getAttribute("aria-label")).toBe("Name of cat 5");

    const name = screen.getByRole("textbox", { name: "Name of cat 1" });
    await user.clear(name);
    await user.type(name, "Tom");
    expect(stored()[0]?.name).toBe("Tom");

    for (const n of [5, 4, 3, 2]) {
      await user.click(screen.getByRole("button", { name: `Remove cat ${n}` }));
    }
    expect(within(list).getAllByRole("listitem")).toHaveLength(1);
    expect(screen.getByRole("button", { name: "Remove cat 1" }).hasAttribute("disabled")).toBe(
      true,
    );

    await user.click(screen.getByRole("button", { name: "Reset to the four" }));
    expect(window.localStorage.getItem("overlord-cats-roster")).toBeNull();
    expect(within(list).getAllByRole("listitem")).toHaveLength(4);
  });
});
