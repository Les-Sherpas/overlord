import { serve } from "@overlord/api/testing/fakeOverlordd";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { lastNotice } from "@/test/notices";
import { ViewableImage } from "./ImageViewer";

const SRC = "data:image/png;base64,c2hvdA==";

function renderViewer(src = SRC, name = "Image 1 of 2") {
  const user = userEvent.setup();
  render(
    <ViewableImage name={name} src={src}>
      <img alt="" src={src} />
    </ViewableImage>,
  );
  return { user };
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("the image viewer", () => {
  it("opens from a labelled trigger, its controls labelled and its title the name", async () => {
    const { user } = renderViewer();
    await user.click(screen.getByRole("button", { name: "Open image 1 of 2 full size" }));
    const dialog = await screen.findByRole("dialog", { name: "Image 1 of 2" });
    for (const name of [
      "Download Image 1 of 2",
      "Open Image 1 of 2 in a new tab",
      "Expand to full screen",
      "Close",
    ]) {
      expect(within(dialog).getByRole("button", { name })).toBeTruthy();
    }
    expect(within(dialog).getByRole("img", { name: "Image 1 of 2" })).toBeTruthy();
  });

  it("F expands; Esc leaves full screen and keeps it open, Esc again closes and gives focus back", async () => {
    const { user } = renderViewer();
    const trigger = screen.getByRole("button", { name: "Open image 1 of 2 full size" });
    await user.click(trigger);
    const dialog = await screen.findByRole("dialog", { name: "Image 1 of 2" });
    await user.keyboard("f");
    expect(within(dialog).getByRole("button", { name: "Exit full screen" })).toBeTruthy();
    // The viewer focuses its Close, which shows its tooltip; one Escape still reaches the dialog.
    expect((await screen.findByRole("tooltip")).textContent).toMatch(/^Close/u);
    await user.keyboard("{Escape}");
    expect(within(dialog).getByRole("button", { name: "Expand to full screen" })).toBeTruthy();
    expect(screen.getByRole("dialog")).toBeTruthy();
    await user.keyboard("{Escape}");
    await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.activeElement).toBe(trigger);
  });

  it("collapses when the browser leaves full screen on its own, and not on another full-screen change", async () => {
    const { user } = renderViewer();
    await user.click(screen.getByRole("button", { name: "Open image 1 of 2 full size" }));
    const dialog = await screen.findByRole("dialog", { name: "Image 1 of 2" });
    await user.keyboard("f");
    const held = document.createElement("div");
    Object.defineProperty(document, "fullscreenElement", { configurable: true, value: held });
    fireEvent(document, new Event("fullscreenchange"));
    expect(within(dialog).getByRole("button", { name: "Exit full screen" })).toBeTruthy();
    Object.defineProperty(document, "fullscreenElement", { configurable: true, value: null });
    fireEvent(document, new Event("fullscreenchange"));
    await waitFor(() =>
      expect(within(dialog).getByRole("button", { name: "Expand to full screen" })).toBeTruthy(),
    );
    Reflect.deleteProperty(document, "fullscreenElement");
  });

  it("downloads a data URI's typed bytes without a fetch the panel's CSP would refuse", async () => {
    vi.stubGlobal("fetch", vi.fn());
    const made: Blob[] = [];
    vi.stubGlobal(
      "URL",
      class extends URL {
        static override createObjectURL = (blob: Blob) => {
          made.push(blob);
          return "blob:x";
        };
        static override revokeObjectURL = () => undefined;
      },
    );
    const clicked: string[] = [];
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (
      this: HTMLAnchorElement,
    ) {
      clicked.push(this.download);
    });
    const { user } = renderViewer(SRC.replace(";base64", ";charset=utf-8;base64"));
    await user.click(screen.getByRole("button", { name: "Open image 1 of 2 full size" }));
    await user.click(await screen.findByRole("button", { name: "Download Image 1 of 2" }));
    await vi.waitFor(() => expect(clicked).toEqual(["Image 1 of 2.png"]));
    expect(fetch).not.toHaveBeenCalled();
    expect(await made[0]?.text()).toBe("shot");
    expect(made[0]?.type).toBe("image/png;charset=utf-8");
  });

  it("opens a new tab directly on click and uses an inert SVG only as an image", async () => {
    const src = "data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'/%3E";
    const blankTab = document.createElement("iframe");
    document.body.append(blankTab);
    const original = blankTab.contentWindow;
    if (original === null) {
      throw new Error("the test could not create a blank tab");
    }
    try {
      original.opener = window;
      const open = vi.spyOn(window, "open").mockReturnValue(original);
      const { user } = renderViewer(src, "Diagram");
      await user.click(screen.getByRole("button", { name: "Open diagram full size" }));
      fireEvent.click(await screen.findByRole("button", { name: "Open Diagram in a new tab" }));
      expect(open.mock.calls[0]?.[0]).toBe("about:blank");
      expect(original.opener).toBeNull();
      expect(original.document.body.querySelector("img")?.getAttribute("src")).toBe(src);
      expect(original.location.href).toBe("about:blank");
    } finally {
      blankTab.remove();
    }
  });

  it("reports when opening a new tab is blocked", async () => {
    vi.spyOn(window, "open").mockReturnValue(null);
    const { user } = renderViewer();
    await user.click(screen.getByRole("button", { name: "Open image 1 of 2 full size" }));
    await user.click(await screen.findByRole("button", { name: "Open Image 1 of 2 in a new tab" }));
    expect(lastNotice()).toMatchObject({ kind: "error", title: "Couldn't open a new tab" });
  });

  it("downloads the original blob so the browser can name it from its MIME type", async () => {
    const src = URL.createObjectURL(new Blob(["<svg/>"], { type: "image/svg+xml" }));
    const { user } = renderViewer(src, "Project diagram");
    let download: { href: string; name: string } | undefined;
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (
      this: HTMLAnchorElement,
    ) {
      download = { href: this.href, name: this.download };
    });
    try {
      await user.click(screen.getByRole("button", { name: "Open project diagram full size" }));
      await user.click(await screen.findByRole("button", { name: "Download Project diagram" }));
      expect(download).toEqual({ href: src, name: "Project diagram" });
    } finally {
      URL.revokeObjectURL(src);
    }
  });

  it("says it couldn't read an image overlordd refuses, and saves nothing", async () => {
    serve({
      "GET /api/files/read": () => Response.json({ error: "No such file" }, { status: 404 }),
    });
    const made = vi.spyOn(URL, "createObjectURL");
    const clicked = vi.spyOn(HTMLAnchorElement.prototype, "click");
    const user = userEvent.setup();
    const src = "/api/files/read?path=%2Ftmp%2Fgone.png";
    render(
      <ViewableImage name="gone.png" src={src}>
        <img alt="" src={src} />
      </ViewableImage>,
    );
    await user.click(screen.getByRole("button", { name: "Open gone.png full size" }));
    await user.click(await screen.findByRole("button", { name: "Download gone.png" }));
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({ kind: "error", title: "Couldn't read the image" }),
    );
    expect(made).not.toHaveBeenCalled();
    expect(clicked).not.toHaveBeenCalled();
  });
});

describe("the image viewer's gestures", () => {
  async function openViewer() {
    const { user } = renderViewer();
    await user.click(screen.getByRole("button", { name: "Open image 1 of 2 full size" }));
    const dialog = await screen.findByRole("dialog", { name: "Image 1 of 2" });
    const stage = dialog.querySelector(".touch-none");
    if (stage === null) {
      throw new Error("the viewer has no stage");
    }
    return { dialog, stage, user };
  }

  const touch = (type: "pointerDown" | "pointerUp", stage: Element, y: number) =>
    fireEvent[type](stage, { clientX: 100, clientY: y, pointerType: "touch" });

  it("expands on a double-click on the picture", async () => {
    const { dialog } = await openViewer();
    fireEvent.doubleClick(within(dialog).getByRole("img", { name: "Image 1 of 2" }));
    expect(within(dialog).getByRole("button", { name: "Exit full screen" })).toBeTruthy();
  });

  it("expands on a double tap, and not on one tap", async () => {
    const { dialog, stage } = await openViewer();
    touch("pointerDown", stage, 100);
    touch("pointerUp", stage, 100);
    expect(within(dialog).getByRole("button", { name: "Expand to full screen" })).toBeTruthy();
    touch("pointerDown", stage, 100);
    touch("pointerUp", stage, 100);
    expect(within(dialog).getByRole("button", { name: "Exit full screen" })).toBeTruthy();
  });

  it("leaves full screen on a swipe down, and not on a short one", async () => {
    const { dialog, stage, user } = await openViewer();
    await user.keyboard("f");
    expect(within(dialog).getByRole("button", { name: "Exit full screen" })).toBeTruthy();
    touch("pointerDown", stage, 100);
    touch("pointerUp", stage, 150);
    expect(within(dialog).getByRole("button", { name: "Exit full screen" })).toBeTruthy();
    touch("pointerDown", stage, 100);
    touch("pointerUp", stage, 200);
    expect(within(dialog).getByRole("button", { name: "Expand to full screen" })).toBeTruthy();
  });
});
